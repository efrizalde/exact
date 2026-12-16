function gameSend(name,[topic,value,requestId,outcomes]){
  const state=[...gameHandles.values()].find(m=>m.name===name);
  if(!state?.ready){
    if(state&&outcomes)queueMicrotask(()=>state.input?.({type:'inputRefused',topic,requestId}));
    gameStatus(name,false,'The world is not ready');
    return;
  }
  function refused(error){
    if(requestId===undefined)return state.refused(error);
    if(error?.code!=='game.input-capacity'||!error.ready){
      state.input({type:'inputRefused',topic,requestId});
      return state.refused(error);
    }
    state.input({type:'inputBlocked',topic,requestId,limit:error.limit});
    if(state.capacity===error.ready)return;
    state.capacity=error.ready;
    error.ready.then(()=>{
      if(state.capacity!==error.ready)return;
      state.capacity=null;
      state.input({type:'inputReady'});
    });
  }
  try{
    const sent=Promise.resolve(state.handle.send(topic,value));
    sent.then(outcomes?()=>state.input({type:'inputAccepted',topic,requestId}):undefined,refused);
  }
  catch(error){refused(error);}
}
