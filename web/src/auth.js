const accountApp=/*account.app*/'',accountIssuer=/*account.issuer*/'',accountSession=/*account.session*/'',accountRows=/*account.rows*/[],accountScoped=/*account.scoped*/[],accountSignIn=/*account.sign-in*/-1,accountSignOut=/*account.sign-out*/-1;
const accountBlank=resources.map(row=>row.value),accountUnsent=mutations.map(m=>m.value);
// Names this tab and the request session. Outside a secure context `randomUUID` is missing.
function accountId(){return typeof crypto.randomUUID==='function'?crypto.randomUUID():Math.random().toString(36).slice(2)+Date.now().toString(36);}
const accountTab=accountId();
// `accountLogin` is the session's generation (LLP 1172.009 E5, E15): 'none' signed out, null
// until confirmed. It stays in this closure: never in storage, a URL, a message or a log.
const initial=read(),loginHeader='Exact-Login',locks=navigator.locks;
let accountGen=0,accountLogin=null,accountRejected=null,accountWait=null,accountHold=true,accountPart=null;
let accountOpening=Promise.resolve(null),accountStage=0,accountAsked=0,accountSeenNow=null,accountTell='arrival';
let accountLease=null,accountPaused=false,accountRefusals=0,accountRetryTimer=null,accountCheck=null,accountVerify=false,accountSubject='';
const accountPendingLeaves=new Map();
function accountClearLeaves(){for(const id of accountPendingLeaves.values())clearTimeout(id);accountPendingLeaves.clear();}
const accountChannel=new BroadcastChannel('exact-auth:'+accountApp+':'+accountIssuer);
accountChannel.onmessage=e=>accountHeard(e.data);

// A tab holds a shared lock while it uses a login. An account POST queues an exclusive lock
// before it asks the others to yield, so a tab that missed the notice still reads after it.
function accountRelease(){
  accountLease?.end?.();
  accountLease=null;
}
function accountAcquire(){
  if(accountLease)return;
  const reader=accountLease={};
  (locks?locks.request(accountChannel.name,{mode:'shared'},()=>{
    if(reader!==accountLease)return;
    return new Promise(end=>{reader.end=end;accountAsk();});
  }):Promise.reject(Error('auth.web needs Web Locks'))).catch(error=>{
    if(reader!==accountLease)return;
    accountRelease();
    accountFenceTurn(error.message);
  });
}
// A frozen document can miss a login change: it keeps no private answer and asks again.
addEventListener('pagehide',e=>{
  accountPaused=true;
  clearTimeout(accountRetryTimer);
  accountRelease();
  accountClearLeaves();
  if(!e.persisted)accountChannel.close();
  else accountFenceTurn();
});
addEventListener('pageshow',e=>{if(e.persisted){accountPaused=false;accountAsk();}});

function accountGate(indices,blocked){
  for(const i of indices){
    const gate=resources[i].gate;
    resources[i].gate=function(item){return !blocked()&&gate.call(this,item);};
  }
}
accountGate(accountScoped,()=>accountHold);
accountGate(accountRows,()=>!accountLease?.end||accountPendingLeaves.size||accountLeaving());
// Whether an account POST of this tab is outstanding; `fresh`, one the running turn made.
function accountLeaving(fresh=false){return mutations.some(m=>m.active.some(e=>e.request?.change&&(!fresh||!e.capability)));}
// An account POST fences before it leaves: its answer's headers can already change the cookie.
// A refused turn takes the POST back and leaves the fence, so the tab fences again and asks.
function accountSend(request,change=false){
  if(accountHold)throw Error('login changed');
  request.login=accountLogin;
  if(change){
    accountFence();
    request.change=true;
    accountTell=true;
    queueMicrotask(()=>{
      if(mutations.some(m=>m.active.some(e=>e.request===request)))return;
      accountHold=accountTell=false;
      accountFenceTurn();
      accountAsk();
    });
  }
  return request;
}
// Checks an answer from the page's own origin before its body is read. The header goes on a
// copy, so the development request trace never holds it.
async function accountFetch(request,options){
  const url=new URL(request.url,location.href);
  const send=()=>fetch(url.href,options);
  if(url.origin!==location.origin)return send();
  if(request.check)request.ask=++accountAsked;
  else options.headers=[...options.headers,[loginHeader,request.login]];
  const gen=accountGen;
  let response;
  if(request.change){
    accountRelease();
    const result=locks.request(accountChannel.name,{signal:options.signal},send);
    accountChannel.postMessage({tab:accountTab,subject:'',sure:false});
    response=await result;
  }else response=await send();
  const value=response.headers.get(loginHeader);
  if(request.check){
    if(!value||!/(^|,)\s*no-store\s*(,|$)/i.test(response.headers.get('Cache-Control')))
      throw Error('the session answer needs an Exact-Login header and Cache-Control: no-store');
    request.login=value;
  }else if(value!==request.login){
    if(gen===accountGen&&!options.signal.aborted){
      accountRejected=request.login;
      accountTell=false;
      accountFenceTurn();
      accountChannel.postMessage({tab:accountTab,changed:true});
      accountAsk();
    }
    throw Error('the answer did not confirm Exact-Login');
  }
  return response;
}
function accountValid(raw){
  if(!raw||!['state','subject','error'].every(k=>typeof raw[k]==='string')||(raw.state==='signed-in')!==!!raw.subject)
    throw Error('expected the account record {state, subject, error}');
}
function accountKeyOf(subject){return subject?JSON.stringify([accountIssuer,subject]):'';}
function accountReaders(raw){
  for(const i of accountRows){
    const row=resources[i],failure=raw.error?['error',raw.error,'']:null;
    const state={value:row.decode(raw),pending:false,failed:!!failure,failure,active:null};
    Object.assign(row,state);
    for(const j of row.members||[])Object.assign(resources[j],state);
  }
}
// A draft can copy any answer, so a fence resets state, visit locals and cached bindings with
// the answers. A queued or outstanding send fails as login-changed and is never sent again.
function accountFence(error=''){
  if(!accountHold){
    restore(initial);
    if(typeof routeLocals!=='undefined')routeLocals.clear();
    if(typeof bindingVersions!=='undefined')bindingVersions=bindingVersions.map(v=>v+1);
  }
  accountGen++;
  accountAsked++;
  accountCheck?.abort();
  accountPart=null;
  accountOpening=Promise.resolve(null);
  accountHold=true;
  accountLogin=null;
  accountReaders({state:error?'error':'signed-out',subject:'',error});
  for(const i of accountScoped){
    const row=resources[i],blank={value:accountBlank[i],pending:false,failed:false,failure:null,active:null};
    Object.assign(row,blank);
    for(const j of row.members||[])Object.assign(resources[j],blank,{value:row.initial()});
  }
  mutations.forEach((m,i)=>{
    const cancelled=m.waiting?.length||m.active.length||m.failure?.[0]==='login-changed';
    const failure=cancelled?['login-changed','login changed','']:null;
    m.value=accountUnsent[i];
    Object.assign(m,{failure,active:[],waiting:[],due:Infinity,next:Infinity,stalled:null});
  });
}
// A fence holds even when its turn cannot commit: the state is fenced without a view, every
// request of the login is retired and the account reports an error. The document keeps its
// last frame until a turn commits.
function accountFenceTurn(error=''){
  const result=turn(()=>accountFence(error));
  if(result!=='CommitRefused')return result;
  accountHold=false;
  accountFence(error||'the page could not show a login change');
  release();
  console.error('auth.web: a fence could not commit: '+turn.error?.message);
  return turn(()=>{});
}
function accountAsk(){
  if(accountPaused||accountPendingLeaves.size||accountLeaving())return;
  if(!accountLease?.end)return accountAcquire();
  if(accountRows.length){turn(()=>{for(const i of accountRows)forced.add(i);});return;}
  accountCheck?.abort();
  accountCheck=new AbortController();
  const request={url:accountSession,check:true};
  accountFetch(request,{headers:{Accept:'application/json'},credentials:'same-origin',cache:'no-store',redirect:'error',signal:accountCheck.signal})
    .then(response=>response.ok?response.json():null)
    .then(raw=>accountConfirm(request,raw),error=>accountConfirm(request,null,error.message));
}
function accountConfirm(request,raw,error){
  if(request.ask!==accountAsked)return;
  const login=request.login;
  try{
    if(error)throw Error(error);
    accountValid(raw);
    if(raw.subject?login.length%4===1||!/^[A-Za-z0-9_-]{22,}$/.test(login):login!=='none')
      throw Error('Exact-Login is "none" signed out and at least 22 base64url characters signed in');
    if(login===accountRejected)throw Error('the session still answers the Exact-Login a source rejected');
    if(accountWait!==null&&raw.subject!==accountWait)throw Error('the session contradicts a login change that was just confirmed');
  }catch(e){
    console.error('auth.web: '+e.message);
    return accountFenceTurn(e.message);
  }
  const result=accountCommit(turn(()=>accountSeen(raw,login)));
  if(result==='Accepted')land();
  return result;
}
function accountSeen(raw,login){
  const moved=accountLogin!==login;
  if(moved&&!accountHold){accountFence();accountTell=!accountVerify;}
  accountReaders(raw);
  accountLogin=login;
  accountSubject=raw.subject;
  accountVerify=false;
  accountRejected=accountWait=null;
  accountSeenNow={subject:raw.subject,moved};
  if(accountHold){accountHold=false;for(const i of accountScoped)forced.add(i);}
}
// A new document or a changed login is told to the other tabs only once its turn committed.
function accountCommit(result){
  const seen=accountSeenNow;
  accountSeenNow=null;
  clearTimeout(accountRetryTimer);
  if(result==='CommitRefused'){
    accountFenceTurn();
    if(accountRefusals<3)accountRetryTimer=setTimeout(accountAsk,250*2**accountRefusals++);
    return result;
  }
  if(result!=='Accepted')return result;
  accountRefusals=0;
  if(seen.moved&&seen.subject){
    accountOpening=accountOpen(accountGen,accountKeyOf(seen.subject));
    accountOpening.catch(()=>{});
  }
  if(accountTell)accountChannel.postMessage({tab:accountTab,subject:seen.subject,sure:true,arrival:accountTell==='arrival'});
  accountTell=false;
  return result;
}
async function accountOpen(gen,key){
  let name,dir;
  try{
    const digest=new Uint8Array(await crypto.subtle.digest('SHA-256',new TextEncoder().encode(accountApp+'\n'+key)));
    name='account-'+Array.from(digest.subarray(0,16),b=>b.toString(16).padStart(2,'0')).join('');
    dir=await(await navigator.storage.getDirectory()).getDirectoryHandle(name,{create:true});
  }catch(error){throw Error('account storage is unavailable: '+(error?.message||error),{cause:error});}
  return gen===accountGen?accountPart={gen,name,dir}:null;
}
// Another tab's notice, never repeated: only a tab that changed the login itself still owes
// its confirmation. `sure:false` precedes that tab's account POST.
function accountHeard(data){
  if(!data||data.tab===accountTab||accountLeaving()||accountPaused)return;
  if(accountTell!==true)accountTell=false;
  if(data.sure===false){
    clearTimeout(accountPendingLeaves.get(data.tab));
    const id=setTimeout(()=>{if(accountPendingLeaves.delete(data.tab))accountAsk();},15000);
    accountPendingLeaves.set(data.tab,id);
    accountFenceTurn();
    accountRelease();
    return;
  }
  // A new document's first confirmation ends every wait: a provider returns in another
  // document. Under this tab's subject it may be only a tab opening, so a ready tab keeps
  // its work and reads the session, which fences it if the generation differs.
  if(data.arrival){
    accountClearLeaves();
    if(!accountHold&&data.subject===accountSubject){accountVerify=true;return accountAsk();}
  }else if(accountPendingLeaves.size){
    clearTimeout(accountPendingLeaves.get(data.tab));
    if(!accountPendingLeaves.delete(data.tab)||accountPendingLeaves.size)return;
  }
  accountWait=data.changed?null:data.subject;
  accountFenceTurn();
  accountAsk();
}
function accountReceive(entry,reply,apply){
  const answer=decodeReply(entry,reply),request=entry.request;
  if(request.check)return accountConfirm(request,answer.raw,answer.failure?.[1]);
  const result=turn(apply(answer));
  if(request.change){
    if(entry.source===accountSignIn&&!answer.failure&&accountContinue(answer.raw))return result;
    if(entry.source===accountSignOut&&answer.raw?.ok===true)accountWait='';
    accountAsk();
  }
  return result;
}
// A sign-in that succeeded may continue at a provider's authorization page: one on this
// page's origin or the configured issuer's, over HTTPS or HTTP to a loopback host (a `blob:`
// URL carries the origin inside it). Every other origin and scheme is refused.
function accountContinue(raw){
  if(!raw||raw.ok!==true||typeof raw.location!=='string')return;
  let next,issuer;
  try{next=new URL(raw.location,location.href);issuer=new URL(accountIssuer);}catch{return;}
  const web=next.protocol==='https:'||next.protocol==='http:'&&['127.0.0.1','localhost','[::1]'].includes(next.hostname);
  if(web&&(next.origin===location.origin||next.origin===issuer.origin)){
    // A continuation belongs to the server. Skip the router's link interception.
    /*routed{*/publishing++;
    try{location.assign(next.href);}finally{publishing--;}/*}else{*/location.assign(next.href);/*}routed*/
    return true;
  }
}
function accountStill(gen){if(gen!==accountGen)throw Error('signed out');}
// The confirmed login's partition. One that cannot open rejects with why (LLP 1172.009 E11).
async function accountFile(name){
  if(name!==undefined&&(typeof name!=='string'||!name||name.startsWith('.')||/[/\\\0]/.test(name)))throw TypeError('a note name is a file name not beginning with "."');
  const gen=accountGen,part=await accountOpening;
  if(!part||part.gen!==gen)throw Error('signed out');
  accountStill(gen);
  return {gen,part};
}
r.exactAccount=Object.freeze({
  partition:()=>accountPart&&accountPart.gen===accountGen?accountPart.name:null,
  async list(){
    const {gen,part}=await accountFile(),names=[];
    for await(const name of part.dir.keys())if(!name.startsWith('.'))names.push(name);
    accountStill(gen);
    return names.sort();
  },
  async read(name){
    const {gen,part}=await accountFile(name);
    let text=null;
    try{text=await(await(await part.dir.getFileHandle(name)).getFile()).text();}
    catch(error){if(error.name!=='NotFoundError'){accountStill(gen);throw error;}}
    accountStill(gen);
    return text;
  },
  // A write is staged under a hidden name, moved into place only while the login it began
  // under holds, and checked again once in place. A refused write removes its stage, and the
  // name too once it was placed or created, so the name it would have written never appears.
  async write(name,text){
    const {gen,part}=await accountFile(name),stage='.stage-'+accountTab+'-'+ ++accountStage;
    const put=async handle=>{
      const out=await handle.createWritable();
      try{await out.write(text);accountStill(gen);await out.close();}
      catch(error){await out.abort().catch(()=>{});throw error;}
    };
    let prior=null;
    try{prior=await(await(await part.dir.getFileHandle(name)).getFile()).arrayBuffer();}
    catch(error){if(error.name!=='NotFoundError'){accountStill(gen);throw error;}}
    accountStill(gen);
    const file=await part.dir.getFileHandle(stage,{create:true});
    let placed=false;
    try{
      await put(file);
      accountStill(gen);
      if(typeof file.move==='function'){await file.move(name);placed=true;}
      else{
        placed=prior===null;
        await put(await part.dir.getFileHandle(name,{create:true}));
        placed=true;
        await part.dir.removeEntry(stage);
      }
      accountStill(gen);
    }catch(error){
      await part.dir.removeEntry(stage).catch(()=>{});
      if(placed){
        if(prior===null)await part.dir.removeEntry(name).catch(()=>{});
        else{
          try{
            const out=await(await part.dir.getFileHandle(name,{create:true})).createWritable();
            await out.write(prior);await out.close();
          }catch{}
        }
      }
      throw error;
    }
  },
});
accountAsk();
