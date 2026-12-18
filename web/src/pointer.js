const pointerHandlers=new WeakMap();
let activePointer;
function retirePointer(node){
  if(activePointer?.node!==node)return;
  const {id}=activePointer;
  activePointer=null;
  if(node.hasPointerCapture(id))node.releasePointerCapture(id);
}
function attachPointer(node,type,run){
  let handlers=pointerHandlers.get(node);
  if(!handlers){
    handlers={};
    pointerHandlers.set(node,handlers);
  }
  handlers[type]=run;
  node.addEventListener(type,e=>{
    if(!e.isPrimary||node._retired)return;
    const id=e.pointerId,drag=activePointer;
    if(drag&&(drag.node!==node||drag.id!==id))return;
    if(!handlers.paired)return run(e);
    if(type==='pointerdown'){
      if(drag||e.button!==0)return;
      handlers.suppress=null;
      node.setPointerCapture(id);
      activePointer={node,id,x:e.clientX,y:e.clientY};
    }else if(drag){
      if(Math.hypot(e.clientX-drag.x,e.clientY-drag.y)>4)handlers.suppress=id;
      if(type==='pointerup')retirePointer(node);
    }else if(type==='pointerup')return;
    run(e);
  });
  if(handlers.paired||!handlers.pointerdown||!handlers.pointerup)return;
  handlers.paired=true;
  const cancel=e=>{
    if(activePointer?.node!==node||activePointer.id!==e.pointerId)return;
    handlers.suppress=e.pointerId;
    retirePointer(node);
    handlers.pointerup(e);
  };
  node.addEventListener('pointercancel',cancel);
  node.addEventListener('lostpointercapture',cancel);
  node.addEventListener('click',e=>{
    if(e.detail&&handlers.suppress===e.pointerId){
      handlers.suppress=null;
      e.preventDefault();
      e.stopImmediatePropagation();
    }
  },true);
}
