function windowShape(node,row){
  if(!node||node.localName!==row.tag||row.ns&&node.namespaceURI!==row.ns)return false;
  if(row.windowPitch!==undefined)return true;
  const rows=row.children||[];
  return node.children.length===rows.length&&rows.every((child,i)=>windowShape(node.children[i],child));
}
function windowAdopt(state,rows){
  for(const slot of [...state.rail.children]){
    const i=Number(slot.getAttribute('aria-posinset'))-1,raw=rows[i],baked=slot.dataset.windowItem;
    const suffix=baked?.lastIndexOf(':')??-1;
    const key=suffix<0?undefined:JSON.stringify(JSON.parse(baked.slice(0,suffix)))+baked.slice(suffix);
    const row=raw&&(typeof windowResolve==='function'?windowResolve(null,raw):raw);
    if(!row||key===undefined||key!==windowItemKey(row.key)||
      slot.children.length!==1||!windowShape(slot.firstElementChild,row)){
      if(typeof windowClearStub==='function')windowClearStub(raw);
      slot.remove();
      continue;
    }
    if(typeof windowResolve==='function')windowResolve(slot,raw);
    slot.dataset.k='w:'+row.key;
    adopt(slot,[row]);
    state.slots.set(i,slot);
    state.observer?.observe(slot);
  }
}
