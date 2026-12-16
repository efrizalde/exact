const gameHandles=new Map();
function gameUpdate(name,apply,status=false){
  return turn(()=>{for(const row of resources)if(row.world===name/*metrics{*/||status&&row.worldSize===name/*}else{*//*}metrics*/)apply(row);});
}
function gameStatus(name,pending,error){
  const failure=error==null?null:['world',String(error),''];
  /*send{*/if(error?.code==='game.input-capacity'||error?.code==='game.invalid-input'){
    failure[0]=error.code;
    failure[2]=error.topic;
  }/*}else{*//*}send*/
  return gameUpdate(name,row=>{
    if(pending)row.value=row.zero();
    row.pending=pending;
    row.failed=error!=null;
    row.failure=failure;
  },true);
}
/*metrics{*/function gameObserveSize(canvas,name,current){
  const rows=resources.filter(row=>row.worldSize===name);
  if(!rows.length)return;
  let width,height;
  const read=()=>{
    if(!current()||(width===canvas.width&&height===canvas.height))return;
    width=canvas.width;height=canvas.height;
    const value={pixelWidth:width,pixelHeight:height};
    turn(()=>{for(const row of rows)row.value=row.decode(value);});
  };
  const observer=new MutationObserver(read);
  observer.observe(canvas,{attributes:true,attributeFilter:['width','height']});
  read();
  if(!current())observer.disconnect();
  return observer;
}/*}else{*//*}metrics*/
/*scale{*/function gameScale(canvas,value){
  canvas._gameScale=value;
  gameHandles.get(canvas._worldId)?.rescale?.();
}/*}else{*//*}scale*/
/*late{*/async function gameModule(url,state) {
  if(!url.endsWith('.json'))return import(url);
  const controller=state.wait=new AbortController(), signal=controller.signal;
  let delay=250;
  while(true){
    const response=await fetch(url,{signal,cache:'no-store',mode:'same-origin',redirect:'error'});
    if(!response.ok)throw Error('Game availability returned HTTP '+response.status);
    const address=await response.json();
    if(address!==null){
      if(typeof address!=='string'||!/^[a-f0-9]{64}$/.test(address))throw Error('Invalid game content address');
      signal.throwIfAborted();
      return import(new URL('../'+address+'/embed.mjs',location.origin+url).href);
    }
    await new Promise((resolve,reject)=>{
      signal.throwIfAborted();
      const timer=setTimeout(()=>{signal.removeEventListener('abort',cancel);resolve();},delay);
      function cancel(){clearTimeout(timer);reject(signal.reason);}
      signal.addEventListener('abort',cancel,{once:true});
    });
    delay=Math.min(2000,delay*2);
  }
}/*}else{*//*}late*/
function gameOpen(id,name){
  if(gameHandles.has(id))return;
  const canvas=worldMounted.get(id);
  const state={name,handle:null,ready:false,sequence:0};
  gameHandles.set(id,state);
  const current=()=>gameHandles.get(id)===state;
  queueMicrotask(async()=>{
    if(!current())return;
    const wrapper=canvas.parentElement;
    const inert=wrapper.inert;
    wrapper.inert=true;
    const label=wrapper.getAttribute('aria-label');
    if(label)canvas.setAttribute('aria-label',label);
    let startupFailure;
    const report=error=>{
      if(!current()||(!state.ready&&startupFailure===String(error)))return;
      if(!state.ready)startupFailure=String(error);
      gameStatus(name,false,error);
      wrapper.dispatchEvent(new ErrorEvent('error',{message:String(error),error}));
    };
    /*send{*/state.refused=report;
    state.input=status=>{
      if(current())wrapper.dispatchEvent(new MessageEvent('message',{data:JSON.stringify(status)}));
    };/*}else{*//*}send*/
    try{
      gameStatus(name,true,null);
      const {mount}=await /*late{*/gameModule(gameBundles.get(name),state)/*}else{*/import(gameBundles.get(name))/*}late*/;
      if(!current())return;
      /*scale{*/let sentScale=canvas._gameScale;/*}else{*//*}scale*/
      /*shortcuts{*/wrapper.addEventListener('keydown',r._claimShortcut);
      state.releaseShortcuts=()=>wrapper.removeEventListener('keydown',r._claimShortcut);/*}else{*//*}shortcuts*/
      const handle=mount(canvas,{
        ...JSON.parse(canvas.dataset.worldOptions||'{}'),
        /*scale{*/...(sentScale===undefined?{}:{renderScale:sentScale}),/*}else{*//*}scale*/
        keyTarget:wrapper,
        onRecord(record,sequence){
          if(!current()||sequence<=state.sequence)return;
          let problem;
          const verdict=gameUpdate(name,row=>{
            try{row.value=row.decode(record);row.failed=false;row.failure=null;}
            catch(error){problem=error;row.failed=true;row.failure=['shape',String(error),''];}
          });
          if(verdict==='Accepted')state.sequence=sequence;
          if(problem)wrapper.dispatchEvent(new ErrorEvent('error',{message:String(problem)}));
        },
        onMessage(topic,payload){
          if(!current())return;
          let data;
          try{
            data=JSON.stringify({topic,payload},(_,value)=>{
              if(typeof value==='bigint'){
                const number=Number(value);
                if(!Number.isSafeInteger(number))throw Error(topic+' requires a safe integer');
                return number;
              }
              if(typeof value==='number'&&!Number.isFinite(value))throw Error(topic+' requires a finite number');
              return value;
            });
          }catch(error){report(error);return;}
          wrapper.dispatchEvent(new MessageEvent('message',{data}));
        },
        onError:report,onRefused:report
      });
      if(!current()){handle.close();return;}
      state.handle=handle;
      if(await handle.ready&&current()){
        state.ready=true;
        /*frames{*/handle.onFrame?.(report=>{
          if(current())canvas.dispatchEvent(new CustomEvent('exactgameframe',{detail:report,bubbles:true}));
        })?.catch(report);/*}else{*//*}frames*/
        /*scale{*/if(sentScale!==undefined){
          let busy=false;
          const hasSize=()=>{
            const {width,height}=canvas.getBoundingClientRect();
            return width>0&&height>0;
          };
          state.rescale=async()=>{
            if(busy||!current())return;
            busy=true;
            try{
              while(current()&&!Object.is(sentScale,canvas._gameScale)){
                if(!hasSize()){
                  if(!state.scaleObserver){
                    state.scaleObserver=new ResizeObserver(state.rescale);
                    state.scaleObserver.observe(canvas);
                  }
                  break;
                }
                const requested=canvas._gameScale;
                try{await handle.renderScale({renderScale:requested});}
                catch(error){
                  if(!hasSize())continue;
                  report(error);
                }
                sentScale=requested;
              }
              if(Object.is(sentScale,canvas._gameScale)){
                state.scaleObserver?.disconnect();
                state.scaleObserver=null;
              }
            }finally{busy=false;}
          };
          state.rescale();
        }/*}else{*//*}scale*/
        wrapper.inert=inert;
        gameStatus(name,false,null);
        /*metrics{*/if(current())state.sizeObserver=gameObserveSize(canvas,name,current);/*}else{*//*}metrics*/
      }
    }catch(error){
      if(!current())return;
      wrapper.inert=inert;
      if(!error?.reported)report(error);
    }
  });
}
function gameClose(id){
  const state=gameHandles.get(id);
  gameHandles.delete(id);
  /*late{*/state.wait?.abort();/*}else{*//*}late*/
  /*scale{*/state.scaleObserver?.disconnect();/*}else{*//*}scale*/
  /*metrics{*/state.sizeObserver?.disconnect();/*}else{*//*}metrics*/
  /*shortcuts{*/state.releaseShortcuts?.();/*}else{*//*}shortcuts*/
  state.handle?.close();
  queueMicrotask(()=>{
    if(hidden||[...gameHandles.values()].some(m=>m.name===state.name))return;
    gameUpdate(state.name,row=>{row.value=row.zero();row.failed=false;row.pending=false;row.failure=null;},true);
  });
}
function gamePost(name,text){
  const state=[...gameHandles.values()].find(m=>m.name===name);
  if(!state?.ready){gameStatus(name,false,'The world is not ready');return;}
  state.handle.post(text);
}
