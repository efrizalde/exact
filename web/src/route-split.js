let routeSplitPane, routeSplitShown=false, routeSplitProject/*split-inert{*/, routeSplitAuthored=false/*}else{*//*}split-inert*/;
/*split-decl{*/const routeSplitNodes=new Map(),routeSplitPanes=[];let routeSplitHostEl=null,routeSplitMeasuredW=null,routeSplitRo=null;
function routeSplitHost(){
  for(const [n]of routeSplitNodes)if(n.isConnected&&n.parentElement)return n.parentElement;
  return r;
}
function routeSplitObserve(host){
  if(!host||host===routeSplitHostEl)return;
  if(routeSplitRo)routeSplitRo.disconnect();
  routeSplitHostEl=host;
  routeSplitMeasuredW=null;
  if(typeof ResizeObserver==='function'){
    routeSplitRo=new ResizeObserver(entries=>{
      const e=entries[entries.length-1];
      const w=e?.contentBoxSize?.[0]?.inlineSize??host.clientWidth;
      if(w!==routeSplitMeasuredW){routeSplitMeasuredW=w;routeSplitDeclCommit();}
    });
    routeSplitRo.observe(host);
  }
}
function routeSplitWidth(){
  const host=routeSplitHost();
  routeSplitObserve(host);
  if(routeSplitMeasuredW!==null)return routeSplitMeasuredW;
  const cw=host?.clientWidth||0;
  return cw>0?cw:0;
}
function routeSplitCleanup(){if(routeSplitRo){routeSplitRo.disconnect();routeSplitRo=null;}routeSplitHostEl=null;routeSplitMeasuredW=null;}
/*split-resize{*/const routeSplitUserW=new Map();let routeSplitRail=null;
function routeSplitStorageKey(name){return routeSplitKeyPrefix+(typeof routeEmbedStorageKey==='string'&&routeEmbedStorageKey?routeEmbedStorageKey+':':'')+name;}
function routeSplitLoadW(name,defW){
  if(routeSplitUserW.has(name))return routeSplitUserW.get(name);
  let v=defW;
  try{const raw=localStorage.getItem(routeSplitStorageKey(name));if(raw!==null){const n=Number(raw);if(Number.isFinite(n)&&n>0)v=n;}}catch{}
  routeSplitUserW.set(name,v);
  return v;
}
function routeSplitSaveW(name,w){
  routeSplitUserW.set(name,w);
  try{localStorage.setItem(routeSplitStorageKey(name),String(Math.round(w)));}catch{}
}
function routeSplitClamp(pref,spec,w,otherSum){
  const lo=spec[2],hi=Math.max(lo,Math.min(spec[3],w-otherSum-240));
  return Math.max(lo,Math.min(hi,pref));
}
function routeSplitSyncRail(host,activeCols,w,fold,modal){
  if(fold||modal||!activeCols.some(c=>c.spec[3]>c.spec[2])){
    if(routeSplitRail&&routeSplitRail.parentElement)routeSplitRail.style.display='none';
    return;
  }
  if(!routeSplitRail||routeSplitRail.parentElement!==host){
    routeSplitRail=document.createElement('div');
    routeSplitRail.dataset.routeSplitRail='';
    host.appendChild(routeSplitRail);
  }
  routeSplitRail.style.display='';
  const keep=new Set();
  for(const col of activeCols){
    if(!(col.spec[3]>col.spec[2]))continue;
    keep.add(col.name);
    let sep=Array.from(routeSplitRail.children).find(n=>n.dataset.routeSplitSep===col.name);
    if(!sep){
      sep=document.createElement('div');
      sep.dataset.routeSplitSep=col.name;
      sep.setAttribute('role','separator');
      sep.setAttribute('aria-orientation','vertical');
      sep.tabIndex=0;
      sep.addEventListener('pointerdown',e=>{
        if(e.button!==0)return;
        e.preventDefault();
        sep.setPointerCapture?.(e.pointerId);
        const startX=e.clientX,startW=sep._curW||col.spec[0];
        const rtl=typeof getComputedStyle==='function'&&getComputedStyle(host).direction==='rtl';
        const onMove=ev=>{
          const dx=rtl?startX-ev.clientX:ev.clientX-startX;
          const next=routeSplitClamp(startW+dx,sep._spec,routeSplitWidth(),sep._otherSum||0);
          routeSplitSaveW(col.name,next);
          routeSplitDeclCommit();
        };
        const onUp=ev=>{
          sep.releasePointerCapture?.(ev.pointerId);
          sep.removeEventListener('pointermove',onMove);
          sep.removeEventListener('pointerup',onUp);
          sep.removeEventListener('pointercancel',onUp);
        };
        sep.addEventListener('pointermove',onMove);
        sep.addEventListener('pointerup',onUp);
        sep.addEventListener('pointercancel',onUp);
      });
      sep.addEventListener('keydown',e=>{
        const rtl=typeof getComputedStyle==='function'&&getComputedStyle(host).direction==='rtl';
        const step=e.shiftKey?64:16;
        let next=null;
        if(e.key==='ArrowLeft')next=(sep._curW||col.spec[0])+(rtl?step:-step);
        else if(e.key==='ArrowRight')next=(sep._curW||col.spec[0])+(rtl?-step:step);
        else if(e.key==='Home')next=sep._spec[2];
        else if(e.key==='End')next=sep._spec[3];
        else if(e.key==='Enter')next=sep._spec[0];
        if(next!==null){
          e.preventDefault();
          routeSplitSaveW(col.name,routeSplitClamp(next,sep._spec,routeSplitWidth(),sep._otherSum||0));
          routeSplitDeclCommit();
        }
      });
      sep.addEventListener('dblclick',()=>{
        routeSplitSaveW(col.name,sep._spec[0]);
        routeSplitDeclCommit();
      });
      routeSplitRail.appendChild(sep);
    }
    sep._spec=col.spec;
    sep._curW=col.curW;
    sep._otherSum=col.otherSum;
    sep.setAttribute('aria-valuemin',String(col.spec[2]));
    sep.setAttribute('aria-valuemax',String(Math.max(col.spec[2],Math.min(col.spec[3],w-col.otherSum-240))));
    sep.setAttribute('aria-valuenow',String(Math.round(col.curW)));
    sep.style.insetInlineStart=col.endOffset+'px';
  }
  for(const child of Array.from(routeSplitRail.children)){
    if(!keep.has(child.dataset.routeSplitSep))child.remove();
  }
}/*}else{*//*}split-resize*/
/*}else{*//*}split-decl*/
/*split-modal{*/const routeSplitModals=new Map();let routeSplitBlocked=false;
function routeSplitModal(){
  const selected=new Set(nav.stack.slice(1).map(visit=>String(visit[0])));
  let blocked=false;
  for(const [node,visit]of routeSplitModals){
    if(!node.isConnected)routeSplitModals.delete(node);
    else if(selected.has(visit))blocked=true;
  }
  if(!blocked){
    for(let i=1;i<nav.stack.length;i++){
      const pr=routeRows.find(r=>r.name===nav.stack[i][1])?.presentation;
      if(pr==='sheet'||pr==='fullscreen'||(pr==='modalOnCompact'&&/*split-decl{*/routeSplitWidth()<600/*}else{*/typeof matchMedia==='function'&&matchMedia('(max-width:599px)').matches/*}split-decl*/)){blocked=true;break;}
    }
  }
  return blocked;
}
/*}else{*//*}split-modal*/
/*split-reading{*/let routeSplitMeasuring=false;/*}else{*//*}split-reading*/
/*split-position{*/let routeSplitActive,routeSplitRetained;
function routeSplitKeep(pane){
  routeSplitRetained=pane===routeSplitActive?pane:undefined;
  routeSplitActive=pane;
}
/*}else{*//*}split-position*/
/*split-bound{*/function routeWidth(value){
  const n=Number(value);
  return n>0&&Number.isFinite(n)?n:0;
}
/*}else{*//*}split-bound*/function routeSplitRoot(key){return String(nav.stack[0][0])===key;}
function routeSplitRemember(node,row){
  /*split-modal{*/const modal=row.attrs['data-route-modal'];
  if(modal!==undefined)routeSplitModals.set(node,modal);/*}else{*//*}split-modal*/
  /*split-decl{*/if(row.attrs['data-route-top']!==undefined&&row.key)routeSplitNodes.set(node,row);/*}else{*//*}split-decl*/
  /*split-reading{*/if(routeSplitMeasuring)$work.splitRows=($work.splitRows||0)+1;/*}else{*//*}split-reading*/
  if(row.split){
    routeSplitPane=node;
    routeSplitProject=row.splitProject;
    /*split-inert{*/routeSplitAuthored=row.attrs.inert==='';/*}else{*//*}split-inert*/
  }else if(routeSplitPane===node){
    routeSplitPane=undefined;
    /*split-inert{*/routeSplitAuthored=false;/*}else{*//*}split-inert*/
  }
}
function routeSplitInert(pane,next){
  /*split-inert{*/next=next||routeSplitAuthored;/*}else{*//*}split-inert*/
  if(pane.inert===next)return;
  if(next){
    const active=/*split-embed{*/r.getRootNode()/*}else{*/document/*}split-embed*/.activeElement;
    if(active&&pane.contains(active))active.blur?.();
  }
  pane.inert=next;
  routeSettleInput(pane);
  /*split-control{*/if(next)controlInside(pane,controlEnd);/*}else{*//*}split-control*/
}
function routeSplitCommit(){
  /*split-decl{*/routeSplitDeclCommit();/*}else{*//*}split-decl*/
  const pane=routeSplitPane;
  /*split-modal{*/const modal=routeSplitModal();/*}else{*//*}split-modal*/
  if(!pane?.isConnected){
    routeSplitPane=routeSplitProject=undefined;
    /*split-decl{*/routeSplitShown=routeSplitPanes.length>0;/*}else{*/routeSplitShown=false;/*}split-decl*/
    /*split-position{*/routeSplitKeep(undefined);/*}else{*//*}split-position*/
    return;
  }
  const top=pane.dataset.routeTop==='true';
  /*split-bound{*/const width=pane.dataset.routeWidth;
  if(width&&pane.parentElement.style.getPropertyValue('--route-width')!==width+'px')
    pane.parentElement.style.setProperty('--route-width',width+'px');
  /*}else{*//*}split-bound*/routeSplitShown=top||/*split-bound{*/!!width||/*}else{*//*}split-bound*/routeSplitMedia.matches;
  /*split-position{*/routeSplitKeep(routeSplitShown?pane:undefined);/*}else{*//*}split-position*/
  /*split-modal{*/routeSplitBlocked=!top&&modal;/*}else{*//*}split-modal*/
  routeSplitInert(pane,!routeSplitShown/*split-modal{*/||routeSplitBlocked/*}else{*//*}split-modal*/);
}
function routeSplitView(key,shown,read){
  /*split-scopes{*/const id='split|'+key,owner=routeSeen;
  let current=scopeCapture(id,()=>read(shown));
  return {children:current.value,splitProject:()=>{
    const previous=routeSeen;
    routeSeen=scopeNew();
    let next;
    try{next=scopeCapture(id,()=>read(true));}finally{routeSeen=previous;}
    scopeRetire(current.scope,next.scope);
    owner.children.set(id,next.scope);
    current=next;
    return next.value;
  }};/*}else{*/return {children:read(shown),splitProject:()=>read(true)};/*}split-scopes*/
}
routeSplitMedia.addEventListener('change',({matches})=>{
  const pane=routeSplitPane;
  if(!pane?.isConnected||pane.dataset.routeTop==='true'||/*split-bound{*/pane.dataset.routeWidth||/*}else{*//*}split-bound*/matches===routeSplitShown)return;
  /*split-position{*/routeScrollResize(()=>{/*}else{*//*}split-position*/
  if(matches&&routeSplitProject){
    /*split-reading{*/$work.splitRegions=($work.splitRegions||0)+1;
    routeSplitMeasuring=true;
    try{/*}else{*//*}split-reading*/
    patch(pane,routeSplitProject());
    /*split-reading{*/}finally{routeSplitMeasuring=false;}/*}else{*//*}split-reading*/
  }
  routeSplitShown=matches;
  /*split-position{*/routeSplitKeep(matches?pane:undefined);if(!matches)routeScrollFinishList(pane);/*}else{*//*}split-position*/
  routeSplitInert(pane,!matches/*split-modal{*/||routeSplitBlocked/*}else{*//*}split-modal*/);
  /*split-position{*/});/*}else{*//*}split-position*/
});
/*split-decl{*/function routeSplitDeclCommit(){
  routeSplitPanes.length=0;
  for(const [n]of routeSplitNodes)if(!n.isConnected)routeSplitNodes.delete(n);
  const host=routeSplitHost();
  const stack=nav.stack,w=routeSplitWidth(),fold=/*split-fold{*/routeFoldMedia.matches/*}else{*/false/*}split-fold*/;
  const modal=typeof routeSplitModal==='function'&&routeSplitModal();
  const cols=new Array(stack.length).fill(0);
  if(!modal){
    let col=0,prevBase=-1;
    const colOwner=[-1,-1,-1];
    for(let i=0;i<stack.length;i++){
      const rIdx=routeRows.findIndex(x=>x.name===stack[i][1]);
      if(i>0&&rIdx>=0&&prevBase>=0&&col<2){
        const rRow=routeRows[rIdx],prevSpec=routeSplits[routeRows[prevBase]?.name];
        const isDesc=Array.isArray(rRow.anc)&&rRow.anc.includes(prevBase);
        if(prevSpec&&isDesc&&(fold||w>=prevSpec[1])&&colOwner[col]===prevBase)col++;
      }
      cols[i]=col;
      if(colOwner[col]<0)colOwner[col]=rIdx;
      prevBase=rIdx;
    }
  }
  const maxCol=cols.length?Math.max(...cols):0;
  const byVisit=new Map();
  for(const [node]of routeSplitNodes){
    const m=/,"(\d+):0"\]\]$/.exec(node.dataset.k||'');
    if(m)byVisit.set(Number(m[1]),node);
  }
  const hasEmpty=!!(host&&host.querySelector(':scope>[data-route-split-empty]'));
  const activeSpecIndices=[];
  for(let i=0;i<stack.length;i++){
    const isTop=i===stack.length-1,c=cols[i],spec=routeSplits[stack[i][1]];
    const activeSplit=!isTop&&spec&&c<maxCol&&!modal&&(fold||w>=spec[1]);
    const topWithEmpty=isTop&&spec&&hasEmpty&&!modal&&(fold||w>=spec[1]);
    if(activeSplit||topWithEmpty)activeSpecIndices.push(i);
  }
  const activeWidths=new Map();
  /*split-resize{*/
  const totalBase=activeSpecIndices.reduce((acc,idx)=>{
    const sp=routeSplits[stack[idx][1]];
    return acc+(sp[3]>sp[2]?sp[2]:sp[0]);
  },0);
  let spare=Math.max(0,w-240-totalBase);
  for(const idx of activeSpecIndices){
    const name=stack[idx][1],sp=routeSplits[name];
    if(sp[3]>sp[2]){
      const pref=routeSplitLoadW(name,sp[0]);
      const extra=Math.max(0,Math.min(sp[3]-sp[2],pref-sp[2],spare));
      spare-=extra;
      activeWidths.set(idx,sp[2]+extra);
    }else{
      activeWidths.set(idx,sp[0]);
    }
  }
  const totalAllocated=activeSpecIndices.reduce((acc,idx)=>acc+(activeWidths.get(idx)??0),0);
  /*}else{*/
  for(const idx of activeSpecIndices)activeWidths.set(idx,routeSplits[stack[idx][1]][0]);
  /*}split-resize*/
  let offset=0;
  /*split-resize{*/const activeCols=[];/*}else{*//*}split-resize*/
  for(let i=0;i<stack.length;i++){
    const node=byVisit.get(stack[i][0]);
    if(!node)continue;
    const isTop=i===stack.length-1,c=cols[i],name=stack[i][1],spec=routeSplits[name];
    node.dataset.routeCol=String(c);
    const activeSplit=!isTop&&spec&&c<maxCol&&!modal&&(fold||w>=spec[1]);
    const topWithEmpty=isTop&&spec&&hasEmpty&&!modal&&(fold||w>=spec[1]);
    if(activeSplit||topWithEmpty){
      const colW=activeWidths.get(i)??spec[0];
      node.dataset.routeList=String(spec[0]);
      node.dataset.routeMin=String(spec[1]);
      node.style.setProperty('--exact-col-offset',offset+'px');
      node.style.setProperty('--exact-col-width',colW+'px');
      if(fold&&maxCol>=2&&c===0)node.dataset.routeSplitFoldHide='';else delete node.dataset.routeSplitFoldHide;
      offset+=colW;
      /*split-resize{*/activeCols.push({name,spec,curW:colW,otherSum:totalAllocated-colW,endOffset:offset});/*}else{*//*}split-resize*/
      routeSplitPanes.push(node);
      routeSplitInert(node,false);
    }else{
      delete node.dataset.routeSplitFoldHide;
      if(isTop&&spec){node.dataset.routeList=String(spec[0]);node.dataset.routeMin=String(spec[1]);}
      else{delete node.dataset.routeList;delete node.dataset.routeMin;}
      if(isTop){node.style.setProperty('--exact-detail-offset',offset+'px');routeSplitInert(node,false);}
      else routeSplitInert(node,true);
    }
  }
  if(host&&host.style)host.style.setProperty('--exact-detail-offset',offset+'px');
  routeSplitShown=routeSplitPanes.length>0;
  /*split-resize{*/if(host)routeSplitSyncRail(host,activeCols,w,fold,modal);/*}else{*//*}split-resize*/
}
/*split-fold{*/routeFoldMedia.addEventListener('change',routeSplitDeclCommit);/*}else{*//*}split-fold*//*}else{*//*}split-decl*/
