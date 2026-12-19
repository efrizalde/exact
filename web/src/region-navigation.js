function regionOwner(rows){
  for(const row of rows){
    const event=row.event?.[1]==='Navigation'?row:row.events?.find(e=>e.event[1]==='Navigation');
    if(event)return {_navigateRun:row.action?e=>row.action(e,row.site,row.instance):event.press};
    const child=row.children&&regionOwner(row.children);
    if(child)return child;
  }
}
// The action writes to a private edit list, and its router remains private until acceptance.
async function regionPrepare(raw,owner,signal,fetchCode){
  for(;;){
    signal.throwIfAborted();
    const base=nav,slots=read(),run=turn,previous=edits,mode=traversing;
    let next,writes;
    try{
      traversing='link';
      turn=body=>{edits=[];body();next=nav;writes=edits;};
      routeInput(raw,owner);
    }catch(error){
      // Refuse the authored turn without retrying it as a document load.
      return {apply(){throw error;}};
    }finally{turn=run;nav=base;edits=previous;traversing=mode;}
    if(!next)return {apply:()=>{}};
    const load=regionLoad(next.stack.at(-1)[1],fetchCode);
    if(load){
      await load;
      signal.throwIfAborted();
      if(nav!==base||read().some((value,i)=>!Object.is(value,slots[i])))continue;
    }
    return {apply:()=>{nav=next;edits=writes;}};
  }
}
