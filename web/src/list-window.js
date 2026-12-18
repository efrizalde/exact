const windowLists=new WeakMap();/*control.height-holder*/
function windowRows(node,row){
  const rows=row.children,pitch=row.windowPitch;
  let state=windowLists.get(node);
  if(!state){
    const rail=/*control.cold-rail*/node.appendChild(document.createElement('div'));
    /*control.cold-style*/rail.style.cssText='position:relative;overflow-anchor:none;flex:none';
    rail.dataset.k='window-rail';
    rail._windowRail=true;
    const abort=new AbortController(),signal=abort.signal;
    const port=/*control.port*/;
    const scrollTarget=/*control.scroll-target*/;
    const run=()=>{
      state.frame=0;
      /*control.retry-before*/windowBand(node,state);/*control.retry-after*/
      /*control.queue-edge*//*control.report-scroll*/
    };
    const queue=()=>{if(!state.frame)state.frame=requestAnimationFrame(run);};
    const onScroll=event=>{
      state.scrollTime=event.timeStamp;
      // Only a scroll can demand a new band before paint. Replacing slots
      // during ResizeObserver delivery can invalidate that same delivery.
      const y=port===node?port.scrollTop/*control.queue-inset*/:scrollY;
      const h=port.clientHeight||innerHeight;
      if(h&&state.rows&&Math.abs(y-state.offset)>h*0.35){
        if(state.frame){cancelAnimationFrame(state.frame);state.frame=0;}
        run();
        return;
      }
      queue();
    };
    state={rail,node,port,pitch,slots:new Map(),keys:new Map(),first:0,end:0,offset:0,lead:1,queue,/*control.item-selection*//*control.recycle-selection*//*control.padding-selection*/
      /*control.make-extent*//*control.scroll-record*//*control.edge-margin*/
      close(){/*control.keep-leading*//*control.close-scopes*/abort.abort();observer.disconnect();cancelAnimationFrame(state.frame);/*control.fragment-close*/}
    };
    const observer=new ResizeObserver(/*control.resize*/);
    /*control.measured-port*/
    /*control.adopt*/
    windowLists.set(node,state);/*control.fragment-open*/
    /*control.work-init*//*control.fragment-work*/
    scrollTarget.addEventListener('scroll',/*control.scroll-queue*/,{passive:true,signal});
    observer.observe(port);
    /*control.observe-document-rail*/
    /*control.listen-pins*/
  }
  /*control.check-pitch*//*control.declared-pins*/if(state.next===rows)return;
  const before=state.next||[],keys=state.keys,changed=[];
  /*control.discover-open*/for(let i=/*control.discover-start*/0;i<rows.length;i++){
    /*control.work-discover*/
    if(keys.get(rows[i].key)!==i)changed.push(i);
  }
  for(let i=rows.length;i<before.length;i++)changed.push(i);
  for(const i of changed)if(i<before.length)keys.delete(before[i].key);
  for(const i of changed)if(i<rows.length)keys.set(rows[i].key,i);/*control.discover-close*/
  state.next=rows;
  /*control.mark-keys*//*control.reuse-heights*/
  state.shorter||=rows.length<before.length;
  /*control.mounted-items*/
  if(rows.length>=before.length){
    /*control.prepare-extent*/
  }
  /*control.deliver-pins*/state.queue();/*control.fragment-queue*/
}
function windowRemoveSlot(state,i,slot){
  if(!slot)return;
  /*control.work-leave*/
  /*control.slot-scope-drop*/patch(slot,[]);
  /*control.unobserve*/
  slot.remove();
  state.slots.delete(i);
  /*control.clear-stub*/
}
/*control.item-runtime*/function windowOutside(first,end,keepFirst,keepEnd,visit){
  for(let i=end-1;i>=Math.max(first,keepEnd);i--)visit(i);
  for(let i=Math.min(end,keepFirst)-1;i>=first;i--)visit(i);
}
// The patcher compares style text. CSSOM writes reformat the whole attribute.
function windowSlotStyle(top,slot){
  const style='position:absolute;inset-inline:0;top:'+top+'px';
  if(slot&&slot.getAttribute('style')!==style)slot.setAttribute('style',style);
  return style;
}
function windowSlot(state,i){
  const row=state.next[i];
  return {tag:'div',key:'w:'+row.key,attrs:{role:'listitem','aria-posinset':i+1,'aria-setsize':state.next.length,
    style:windowSlotStyle(state.offsetAt(i))},/*control.slot-item*/};
}
function windowBand(node,state/*control.fragment-argument*//*control.placement-argument*/){
  const {rail,port,slots,next:rows,rowAt,offsetAt}=state;
  if(!node.isConnected/*control.detached-pins*/)return;
  const height=/*control.edge-height*/port.clientHeight;/*control.port-rect*//*control.read-padding*/
  let actual=/*control.read-offset*/;
  /*control.work-frame*/
  if(!height/*control.hidden-pins*//*control.hidden-document-rail*/)return;
  /*control.observe-approach*/const previous=state.rows;
  let offset=actual,changed=previous!==rows;
  const at=rowAt(actual),key=previous?.[at]?.key;
  const top=offsetAt(at);
  /*control.revise-extent*/
  if(changed&&key!==undefined&&/*control.anchor-active*/){
    /*control.key-offset*/
  }
  /*control.measured-placement*/
  if(state.shorter){
    state.shorter=false;
    /*control.shrink-source*/
    if(!state.keys.has(key))offset=actual=/*control.read-clamped*/;
  }
  /*control.fragment-offset*/const start=rowAt(offset),bottom=offset+height,last=rowAt(bottom);
  const delta=offset-state.offset;
  if(!start)state.lead=1;
  else if(start!==state.start&&delta)state.lead=Math.sign(delta);
  // Pitch-scaled velocity-adaptive leading overscan (`LLP 1250.003` D3): small dense rows
  // (e.g. 64 px crypto) expand up to 1.25x viewport during fast wheel bursts while tall rich
  // rows (200+ px) cap at <= 4 extra rows so rAF CPU stays tight.
  const pitch=Math.max(1,state.pitch);
  const absDelta=Math.abs(delta);
  // One jump needs only the new visible band. A second movement in
  // the same direction within three 60 Hz frames can need more rows.
  const moving=!changed&&state.scrollTime!==undefined&&absDelta>height*0.18&&absDelta<height*2.5;
  const fast=moving&&state.lastDelta*delta>0&&state.scrollTime-state.lastTime<=50;
  if(changed||delta){
    state.lastDelta=moving?delta:0;
    state.lastTime=state.scrollTime;
  }
  state.scrollTime=undefined;
  const maxExtra=pitch<100?Math.ceil((height*1.25)/pitch):Math.min(4,Math.ceil(height/pitch));
  const extra=fast?Math.min(maxExtra,Math.max(2,Math.ceil(absDelta*1.5/pitch))):1;
  const first=Math.min(rows.length,Math.max(0,start-1-(state.lead<0?extra:0)));
  const end=Math.min(rows.length,Math.max(first,last+(offsetAt(last)<bottom)+1+(state.lead>0?extra:0)));
  state.offset=offset;
  state.start=start;
  /*control.leading*//*control.read-pins*//*control.include-pins*/
  /*control.publish-extent*/
  if(!changed&&first===state.first&&end===state.end/*control.same-pins*//*control.same-offset*/)return;
  const leave=i=>{
    /*control.keep-pin*/
    /*control.leave-slot*/
  };
  if(changed){
    const wanted=Array.from({length:end-first},(_,i)=>first+i)/*control.merge-pins*/;
    patch(rail,wanted.map(i=>windowSlot(state,i)));
    /*control.unwatch-band*/
    slots.clear();
    wanted.forEach((i,j)=>{
      const slot=rail.children[j];
      slots.set(i,slot);
      /*control.observe*/
    });
    /*control.work-publish*/
    state.rows=rows;
  }else{
    /*control.pool-init*/windowOutside(state.first,state.end,first,end,leave);
    /*control.leave-pins*/
    /*control.enter-band*/i=>{
      /*control.skip-pin*/
      /*control.enter-slot*/let next=slots.get(i+1)||null;/*control.order-leading-pin*/
      /*control.order-pins*/
      rail.insertBefore(slot,next);
      slots.set(i,slot);
      /*control.work-enter*/
      /*control.observe-crossing*/
    }/*control.finish-band*//*control.pool-drain*/
    /*control.reset-rail-slots*/
  }
  state.first=first;
  state.end=end;
  /*control.save-pins*/
  if(/*control.fragment-write*/offset!==actual)/*control.scroll-owner*/
}
function windowDropTree(node){/*control.disconnect-intersection*//*control.drop-node-scope*/
  const state=windowLists.get(node);
  if(state){state.close();windowLists.delete(node);}
  for(const child of node.children??node._slots?.values()??[])windowDropTree(child);
}
r.addEventListener('exact-retire',()=>windowDropTree(r));
