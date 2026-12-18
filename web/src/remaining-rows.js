function remainingRows(parent,node,retire){
  const old=retire?[]:new Map();
  const end=node.parentNode===parent?null:parent.firstElementChild.nextElementSibling;
  for(;node!==end;node=node.nextElementSibling){
    if(retire){old.push(node);continue;}
    const key=node.getAttribute('data-k');
    old.set(old.has(key)?Symbol():key,node);
  }
  return old;
}
