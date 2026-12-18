function windowReuse(node,row){
  node.dataset.k=row.key;
  if(row.press&&!node._door)node._door=e=>r.contains(node)&&node._press?node._press(e):'Dropped';
  const attrs=row.attrs;
  for(const name of node.getAttributeNames()){
    if(name!=='data-k'&&!Object.hasOwn(attrs,name))node.removeAttribute(name);
  }
  for(const name in attrs){
    if(!Object.hasOwn(attrs,name))continue;
    const value=attrs[name];
    /*control.style*/if(value===null){node.removeAttribute(name);continue;}
    const s=String(value);
    if(node.getAttribute(name)!==s)node.setAttribute(name,s);
  }
  if(row.text!==undefined){
    const value=String(row.text);
    if(node.firstElementChild){node.textContent=value;node._text=node.firstChild;node._rows=null;}
    else{
      node._text??=node.firstChild;
      if(node._text){if(node._text.data!==value)node._text.data=value;}
      else if(node.textContent!==value){node.textContent=value;node._text=node.firstChild;}
    }
  }else{
    if(node._text){node._text.remove();node._text=null;}
    const kids=row.children||[],dom=node.children;
    let di=0;
    for(let ki=0;ki<kids.length;ki++){
      const kr=kids[ki];
      let kn=dom[di];
      if(kn&&kn.localName===kr.tag&&(!kr.ns||kn.namespaceURI===kr.ns)){
        windowReuse(kn,kr);
        di++;
      }else{
        let found=-1;
        for(let j=di+1;j<dom.length&&j<=di+3;j++){
          if(dom[j].localName===kr.tag&&(!kr.ns||dom[j].namespaceURI===kr.ns)){found=j;break;}
        }
        if(found>=0){
          const reused=dom[found];
          node.insertBefore(reused,dom[di]);
          windowReuse(reused,kr);
          di++;
        }else{
          const fresh=kr.ns?document.createElementNS(kr.ns,kr.tag):document.createElement(kr.tag);
          windowReuse(fresh,kr);
          node.insertBefore(fresh,dom[di]||null);
          di++;
        }
      }
    }
    while(dom.length>di)dom[dom.length-1].remove();
    node._rows=kids;
  }
  /*control.reset-node*/node._row=row;
  node._press=row.press;
  if(row.inert!==undefined){const inert=!!row.inert||attrs.inert==='';if(node.inert!==inert)node.inert=inert;}
  if(node.onclick!==(row.press?node._door:null))node.onclick=row.press?node._door:null;
}
function windowShapeSig(item){
  const k1=item.children,k2=k1?.[0]?.children;
  return item.tag+':'+(k1?.length??-1)+':'+(k1?.[0]?.tag??'')+':'+(k2?.length??-1);
}
function windowDomSig(node){
  const c0=node?.firstElementChild;
  return node?node.localName+':'+node.children.length+':'+(c0?.localName??'')+':'+(c0?c0.children.length:-1):'';
}
function windowTakePool(pool,state,i){
  const stub=state.next[i],item=windowResolve(null,stub);
  let pick=pool.length-1,wantSig;
  if(pick>0){
    wantSig=windowShapeSig(item);
    for(let j=pick;j>=0;j--){
      const child=pool[j].firstElementChild;
      if(child&&child.localName===item.tag&&(!item.ns||child.namespaceURI===item.ns)){
        pick=j;
        if((pool[j]._shape??=windowDomSig(child))===wantSig)break;
      }
    }
  }
  const slot=pick===pool.length-1?pool.pop():pool.splice(pick,1)[0];
  const child=slot.firstElementChild;
  const reuse=child&&child.localName===item.tag&&(!item.ns||child.namespaceURI===item.ns);
  if(reuse)windowResolve(slot,stub);
  else patch(slot,[]);
  slot.dataset.k='w:'+item.key;
  slot.setAttribute('aria-posinset',i+1);
  const size=String(state.next.length);
  if(slot.getAttribute('aria-setsize')!==size)slot.setAttribute('aria-setsize',size);
  windowSlotStyle(state.offsetAt(i),slot);
  if(reuse){
    windowReuse(child,item);
    slot._windowItem=item;
    /*control.reset-slot*/slot._rows=[item];
  }else windowPatchItem(slot,stub);
  slot._shape=wantSig;
  return slot;
}
