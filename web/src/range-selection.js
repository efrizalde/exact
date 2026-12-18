function pickRange(count,selected,render){
  const last=render.accepted;
  const rebuild=!last||count!==last.nodes.length;
  const rows=rebuild?$range(count).map(render):[];
  if(!rebuild&&selected!==last.selected){
    for(const id of [last.selected,selected]){
      if(Number.isInteger(id)&&id>=0&&id<count)rows.push([id,render(id)]);
    }
  }
  rows.pick={render,selected,rebuild};
  return rows;
}

// The renderer belongs to one unconditional site in this session. Only
// commit publishes the next selection and the nodes for its numeric keys.
function commitPick(parent,rows){
  const {render,selected,rebuild}=rows.pick;
  if(rebuild){
    patch(parent,rows,true);
    render.accepted={nodes:Array.prototype.slice.call(parent.children),selected};
  }else{
    const last=render.accepted;
    for(const [id,row] of rows){
      const node=last.nodes[id];
      patch({children:[node],firstElementChild:node},[row],true);
    }
    last.selected=selected;
  }
  rows.length=0;
}
