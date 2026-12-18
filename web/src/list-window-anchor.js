/*window-kept{*/function windowRestore(state,key,y){
  const a=state?.heights?.leading;
  if(state)state.pixelEntry=a?undefined:key;
  if(a?.[0]===key&&/*control.recorded-offset*/===y){
    state.arm=false;
    if(state.indexed!==state.next)return;
    const next=windowOffset(state,a[1],a[2]);
    if(next!==undefined)return /*control.restored-offset*/;
  }
  return y;
}
/*}else{*/function windowAnchor(node){
  const state=windowLists.get(node),rows=state?.rows;
  if(!rows?.length)return;
  const {port,rail,offsetAt,rowAt}=state,at=/*control.offset-read*/;
  const i=rowAt(at);
  if(at>=0&&rows[i])return [rows[i].key,at-offsetAt(i),i];
}/*}window-kept*/
function windowOffset({/*window-kept{*//*}else{*/next,/*}window-kept*/keys,offsetAt},key,within/*window-kept{*//*}else{*/,rows,i/*}window-kept*/){
/*window-kept{*/  const i=keys.get(key);
/*}else{*/  if(rows===next)i=keys.get(key);
  else if(rows?.[i]?.key!==key)i=rows?.findIndex(row=>row.key===key);
/*}window-kept*/  if(i>=0)return offsetAt(i)+within;
}
