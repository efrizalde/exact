function hostFind(rows,id){
  for(const row of rows){
    if(row.attrs['data-testid']===id)return row;
    const found=hostFind(row.children||[],id);if(found)return found;
  }
}
function hostTexts(row,out=[]){
  if(!row)return out;
  if(row.text!==undefined)out.push(String(row.text));
  if(row.attrs.value!==undefined)out.push(String(row.attrs.value));
  for(const child of row.children||[])hostTexts(child,out);
  return out;
}
// A named text read uses current page inputs, including deferred covered bindings.
// Reading prepares no DOM and advances no revision; normal turns keep covered rows.
if(typeof kept==='function'){const hostKept=kept;kept=(id,key,inputs,compute)=>hostReading?compute():hostKept(id,key,inputs,compute);}
function hostReadRows(){hostReading=true;try{return view();}finally{hostReading=false;}}
function hostProperty(property){
  const schema=hostStyleSchema[property];if(!schema)throw Error('No schema style property '+property+'; use a schema style property');
  const [fallback,css,inherited]=schema;
  return css===true?[fallback,property.replaceAll('_','-'),inherited]:schema;
}
r.sessionHost={
  node:id=>[...r.querySelectorAll('[data-testid]')].find(n=>n.dataset.testid===id),
  texts:id=>hostTexts(hostFind(hostReadRows(),id)),
  setTokens:hostSetTokens,
  style(id,property){
    const [fallback,defaultCss]=hostProperty(property);
    const node=this.node(id);if(!node)return null;
    const css=defaultCss??hostSites[node.dataset.site]?.style_css?.[property];
    if(!css)return String(fallback);
    const value=getComputedStyle(node).getPropertyValue(css);
    if(css!=='color')return value;
    if(!/^rgba?\(/.test(value))throw Error('Cannot normalise '+value+'; use an sRGB colour');
    const [red,green,blue,alpha=1]=value.match(/[\d.]+/g).map(Number);
    return '#'+[red,green,blue,Math.round(alpha*255)].map(v=>Math.round(v).toString(16).padStart(2,'0')).join('');
  },
  styleTrace(id,property){
    const [fallback,defaultCss,inherited]=hostProperty(property);
    const nodes=[...r.querySelectorAll('[data-site]')],number=n=>nodes.indexOf(n),numeric=/^(?:node )?([0-9]+)$/.exec(id);
    const first=numeric&&Number(numeric[1])<=0xffffffff?nodes[Number(numeric[1])]:this.node(id);if(!first)throw Error('No mounted node '+id+'; use a mounted test id or node number');
    const read=n=>{
