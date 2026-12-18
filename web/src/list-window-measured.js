// The index holds measured deviations from the estimate.
function measuredWindowExtent(state,observer,/*control.width-parameter*/signal,scrollTarget){
  /*control.pitch-binding*/ {rail,pitch,queue,port,node}=state;
  let rows=[],width,invalid=false,anchor;
  /*window-kept{*/let visit,heights;
  function useVisit(){
    visit=routeTop()[0];
    const key=JSON.stringify([visit,node.dataset.k]);
    state.heights=heights=windowHeights.get(key)??new Map();
    windowHeights.delete(key);
    if(windowHeights.size===32)windowHeights.delete(windowHeights.keys().next().value);
    windowHeights.set(key,heights);
  }
  useVisit();state.reuse=heights.size;
  /*}else{*/const heights=new Map();/*}window-kept*/
  const tree=new Map(),pending=new Map(),dirty=new Set();/*control.fresh-heights*/
  state.markKeys=positions=>{/*control.retire-approach*/for(const i of positions)dirty.add(i);};
  const reset=()=>{invalid=true;pending.clear();/*control.reset-approach*/queue();};
  state.resize=entries=>{
    for(const entry of entries){
      if(entry.target===/*control.width-target*/){
        const next=entry.contentRect.width;
        /*window-kept{*/if((heights.width??next)!==next)reset();
        if(!invalid)heights.width=next;
        /*}else{*/if(width!==undefined&&width!==next)reset();/*}window-kept*/
        width=next;
      }else if(entry.target.parentElement===rail){
        const key=entry.target.firstElementChild?.dataset.k;
        const height=entry.contentRect.height;
        if(key!==undefined&&(height>0||entry.target.getClientRects().length))pending.set(key,height);
      }
    }
    return !invalid&&pending.size>0;
  };
  const fonts=document.fonts;
  let ready;
  function settle(){
    const pending=fonts.ready;
    if(pending===ready)return;
    ready=pending;
    ready.then(()=>{if(!signal.aborted)reset();});
  }
  fonts.addEventListener('loading',settle,{signal});
  if(fonts.status==='loading')settle();
  function adjust(i,from,to){
    const delta=(to??pitch)-(from??pitch);
    if(!delta)return false;
    for(i++;i<=state.next.length;i+=i&-i){
      /*control.work-add*/
      tree.set(i,(tree.get(i)||0)+delta);
    }
    return true;
  }
  function deviationAt(i){
    let y=0;
    for(;i>0;i-=i&-i){
      /*control.work-sum*/
      y+=tree.get(i)||0;
    }
    return y;
  }
  state.offsetAt=i=>i*pitch+deviationAt(Math.min(i,rows.length));
  state.rowAt=y=>{
    let i=0;
    for(let step=2**Math.floor(Math.log2(rows.length||1));step>=1;step/=2){
      /*control.work-search*/
      const j=i+step,cost=(tree.get(j)||0)+step*pitch;
      if(j<=rows.length&&cost<=y){y-=cost;i=j;}
    }
    return i;
  };
  state.revise=(next,key,d,actual)=>{
    /*control.apply-pitch*//*window-kept{*/
    let reuse;
    if(rows!==next&&visit!==routeTop()[0]){
      useVisit();reuse=!invalid&&heights.width===width;
      rows=next;pending.clear();dirty.clear();invalid=true;
    }/*}else{*//*}window-kept*/
    /*window-element{*/
    if(travel){
      if(rows!==next||invalid||anchor||state.pressed||travel.event.defaultPrevented)travel=null;
      else travel.y=actual;
    }
    // Preserve a jump to the old end only for the tail's first measurement.
    // A change of rows, geometry or scroll position cancels the landing.
    if(state.jump||pending.size){
      const atEnd=actual>0&&Math.abs(state.total-actual-state.height)<1;
      if(travel||port!==node||rows!==next||invalid||anchor||state.pressed||!atEnd)state.jump=0;
      else{
        const last=rows.at(-1)?.key;
        if(pending.has(last)&&!state.measured(last))state.jump=actual;
      }
    }
    /*}else{*//*}window-element*/
    const y=(anchor||invalid)&&port.scrollTop;
    if(anchor&&(anchor.k!==key||anchor.y!==y||!state.keys.has(key)))anchor=undefined;
    let changed=invalid;
    if(invalid){
      if(actual>=0&&y>0&&state.keys.has(key))anchor??={k:key,d,y};
      invalid=false;
      tree.clear();/*control.clear-fresh*//*window-kept{*/
      heights.width=width;
      // Equal row keys can have different heights in another visit of the same list.
      if(reuse)for(const [k,h] of heights){
        const i=state.keys.get(k);
        if(i!==undefined)adjust(i,undefined,h);
      }else /*}else{*//*}window-kept*/heights.clear();/*control.reset-rail*/
      for(const slot of state.slots.values()){observer.unobserve(slot);observer.observe(slot);}
    }
    const before=rows.length,after=next.length;
    for(let i=after+1;i<=before;i++)tree.delete(i);
    let inherited;
    for(let i=before+1;i<=after;i++){
      const left=i-(i&-i);
      if(left>=before)continue;
      inherited??=deviationAt(before);
      const value=inherited-deviationAt(left);
      if(value)tree.set(i,value);
    }
    for(const i of dirty){
      /*control.work-reindex*/
      const oldKey=rows[i]?.key,newKey=next[i]?.key;
      if(oldKey===newKey)continue;
      adjust(i,heights.get(oldKey),heights.get(newKey));
      if(!state.keys.has(oldKey))/*control.forget-height*/
    }
    /*control.indexed-rows*/rows=next;
    dirty.clear();
    for(const [key,height] of pending){
      const i=state.keys.get(key);
      if(i===undefined)continue;
      /*control.work-measure*/
      changed=adjust(i,heights.get(key),height)||changed;
      heights.set(key,height);/*control.record-fresh*/
    }
    pending.clear();
    return changed;
  };
  state.restore=(offset,d,placing)=>{
    /*control.work-anchor*/
    /*window-element{*/
    if(travel){
      // A correction during the browser's animation can stop it mid-list.
      if(placing||!travel.done)return travel.y;
      const end=travel.event.key==='End';
      travel=null;
      return end?Math.max(0,Math.ceil(state.offsetAt(rows.length)-state.height)):0;
    }
    if(state.jump){
      // Placement moves the slots. Only the frame can extend the rail.
      const y=state.jump;
      if(!placing)state.jump=0;
      const end=state.offsetAt(rows.length)-state.height;
      // Round toward the end. The scroller clamps to its actual limit.
      if(end>y)return placing?y:Math.ceil(end);
    }
    /*}else{*//*}window-element*/
    if(!anchor)return offset;
    const h=heights.get(anchor.k);
    // Delivery can place slots before the rail can accommodate the restored offset.
    const depth=placing?Math.min(anchor.d,d):anchor.d;
    if(h!==undefined&&!placing)anchor=undefined;
    return offset+Math.min(depth,Math.max(0,(h??pitch)-1))-d;
  };
  state.move=offset=>{
    /*control.work-correct*/
    /*control.travel-before*/
    /*control.scroll-owner*/
    // Use the accepted position because the browser can clamp or round the write.
    /*control.save-travel*/
  };
  state.measured=key=>/*control.measured-keys*/.has(key);
  /*control.approached*/state.observer=observer;
  const options={passive:true,signal};
  /*window-element{*/
  let travel;
  if(port===node&&'onscrollend' in node){
    const cancel=()=>{travel=null;};
    node.addEventListener('keydown',event=>{
      if(!event.isTrusted)return;
      cancel();
      if(event.target!==node||event.isComposing||event.defaultPrevented||
        event.metaKey||event.ctrlKey||event.altKey||event.shiftKey)return;
      const forward=event.key==='End'&&node.scrollTop+state.height+1<state.total;
      if(forward||(event.key==='Home'&&node.scrollTop>0))travel={event};
    },options);
    for(const name of ['blur','wheel','pointerdown','touchstart'])node.addEventListener(name,cancel,options);
  }
  /*}else{*//*}window-element*/
  scrollTarget.addEventListener('scrollend',()=>{
    /*window-element{*/if(travel)travel.done=true;/*}else{*//*}window-element*/
    state.scrolling=false;
    queue();
  },options);
  scrollTarget.addEventListener('pointerdown',()=>{anchor=undefined;state.pressed=true;},options);
  /*control.focus-reset*/
  for(const name of ['pointerup','pointercancel','dragend'])addEventListener(name,()=>{
    if(state.pressed){state.pressed=false;queue();}
  },options);
  state.publish=(total,force)=>{
    const before=state.total;
    if(!force&&total<before&&(state.scrolling||state.pressed))return;
    if(total!==before){
      state.total=total;
      rail.style.height=total+'px';
    }
  };
}
