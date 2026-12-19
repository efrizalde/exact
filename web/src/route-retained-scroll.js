const routeScrollFrames=new WeakMap(),routeScrollMounts=new WeakMap(),routeScrollActive=new Map();
let routeScrollMount=0,routeScrollSelection;
function routeScrollAdd(node){
  if(Element.prototype.matches.call(node,scrollers))routeScrollMounts.set(node,++routeScrollMount);
}
function routeScrollConfirm(tabChanged,visit){
  const previous=routeScrollActive.get(nav.tab);
  routeScrollSelection=undefined;
  if(previous?.visit===visit){
    if(tabChanged)routeScrollSelection=previous;
    if(previous.mount===routeScrollMount)return;
  }
  routeScrollActive.set(nav.tab,{visit,mount:routeScrollMount});
}
function* routeScrollReset(selection/*split-top{*/,skip/*}else{*//*}split-top*/){
  for(const node of routeScrollers(/*split-top{*/skip/*}else{*//*}split-top*/)){
    let owner;
    if(routeScrollMounts.get(node)<=selection.mount)
      for(let parent=node;parent&&parent!==r;parent=parent.parentElement){
        owner=routeScrollFrames.get(parent);
        if(owner!==undefined)break;
      }
    if(owner!==selection.visit[0])yield node;
  }
}
