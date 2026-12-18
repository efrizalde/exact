// Only the module loads asynchronously. Never capture a node or a source
// across that boundary. The new turn reads the current document.
let liveReader,readerWarning=false;
function readerUnavailable(){
  liveReader=null;
  if(!readerWarning)console.warn('Exact could not load live Markdown. Showing literal text.');
  readerWarning=true;
}
Promise.resolve().then(()=>WebAssembly.instantiate(Uint8Array.from(atob('/*reader*/'),c=>c.charCodeAt(0))))
  .then(({instance})=>{
    if(hidden)return;
    liveReader=instance.exports;
    /*editor{*/for(const editor of r.querySelectorAll('[data-exact-editor]'))editor._styled?.refresh();
    const field=document.activeElement;
    if(field?.hasAttribute('data-exact-editor')){
      field.dispatchEvent(new Event('select'));
      if(field===document.activeElement)field.dispatchEvent(new Event('selectionchange'));
    }/*}else{*//*}editor*/
    if(turn(()=>{})!=='Accepted')readerUnavailable();
  }).catch(readerUnavailable);
// The keyed element owns its current source and rendered result. Removing
// the element releases both, and moving it preserves both.
function patchMarkdown(node,{text,key}){
  /*editor{*/const links=node.dataset.markdownPreview==='true'?1:node.dataset.markdownLinks==='true'?2:0;
  const tables=node.dataset.markdownTables==='true',mode=links+(tables?4:0);
  if(node._mode!==mode){
    if(node._mode&1)node.removeAttribute('title');
    node._markdown=null;
  }
  node._mode=mode;/*}else{*//*}editor*/
  if(liveReader&&node._markdown===text)return;
  const children=liveReader&&liveMarkdown(text,key/*editor{*/,links,tables/*}else{*//*}editor*/);
  node._markdown=liveReader?text:undefined;
  node._text=null;
  /*editor{*/if(children&&links===1){
    const caption=readerCaption(children).trim().split('\n',1)[0];
    node._rows=node._ranges=null;
    node.title=caption;node.textContent=caption;
    return;
  }
  node._ranges=children&&readerRanges(children,[]);/*}else{*//*}editor*/
  if(children){
    if(!node.firstElementChild)node.textContent='';
    patch(node,children);
    /*editor{*/if(links===2)for(const a of node.querySelectorAll('a')){
      a.onclick=e=>e.stopPropagation();
      a.onkeydown=e=>{if(e.key==='Enter')e.stopPropagation()};
    }/*}else{*//*}editor*/
  }else{
    node._rows=null;
    if(node.firstElementChild||node.textContent!==text)node.textContent=text;
  }
}
/*editor{*/function readerCaption(rows){
  return rows.map(row=>{
    if(row.tag==='tbody')return '';
    if(row.tag==='tr')return '\n'+row.children.map(c=>readerCaption(c.children)).join(' · ')+'\n';
    return row.text??readerCaption(row.children);
  }).join('');
}
function readerRanges(rows,ranges){
  for(const row of rows){
    if(row.children)readerRanges(row.children,ranges);
    else ranges.push([row.text.length,...row.range]);
  }
  return ranges;
}
function tablePieces(text,key,links,parts){
  let pos=0,count=0;
  const next=()=>{const n=parts.getUint32(pos,true);pos+=4;return n};
  function piece(){
    const a=next(),b=next(),source=text.slice(a,b),id='p'+pos+'-'+key;
    const runs=liveMarkdown(source,id,links)??[{tag:'span',key:id,attrs:{},text:source,range:[0,b-a]}];
    count+=Math.max(1,runs.length);
    for(const run of runs)run.range=run.range.map(n=>n+a);
    return runs;
  }
  const box=(tag,children,attrs={})=>({tag,children,attrs,key:tag+pos+'-'+key});
  const out=[];
  while(pos<parts.byteLength){
    const n=next();
    if(!n)out.push(...piece());
    else{
      const rows=[],width=parts.getUint32(pos,true),at=parts.getUint32(pos+4,true);
      const line=text.slice(text.indexOf('\n',at)+1).split('\n',1)[0];
      const rule=line.match(/:?-+:?/g)??[];
      if(rule.length!==width||n*width>512)return;
      const align=rule.map(s=>!s.endsWith(':')?'left':s.startsWith(':')?'center':'right');
      for(let r=0;r<n;r++){
        const cells=[],size=next();
        for(let c=0;c<width;c++){
          const runs=c<size?piece():[],style='text-align:'+align[c]+';';
          const cell=r===0?box('th',runs,{style,scope:'col'}):box('td',runs,{style});
          cell.key+='-'+c;
          cells.push(cell);
          if(count>512)return;
        }
        if(size>width)pos+=8*(size-width);
        rows.push(box('tr',cells));
      }
      out.push(box('div',[box('table',[box('thead',rows.slice(0,1)),box('tbody',rows.slice(1))])],{class:'exact-markdown-table'}));
    }
    if(count>512)return;
  }
  return out;
}/*}else{*//*}editor*/
/*editor{*/function markdownLink(raw){
  if(!/^(https?:\/\/[^/]|\/(?!\/))/i.test(raw)||/[\\\u0000-\u0020\u007f]/.test(raw))return;
  try{
    const url=new URL(raw,location.href);
    if(['https:','http:'].includes(url.protocol)&&!url.username&&!url.password)
      return {href:url.href,target:'_blank',rel:'external noopener noreferrer'};
  }catch{}
}/*}else{*//*}editor*/
function liveMarkdown(text,key/*editor{*/,links,tables/*}else{*//*}editor*/){
  /*editor{*/const limit=links||tables?65536:16384;/*}else{*//*}editor*/
  if(text.length>/*editor{*/limit/*}else{*/16384/*}editor*/)return;
  try{
    const bytes=new TextEncoder().encode(text);
    if(bytes.length>/*editor{*/limit/*}else{*/16384/*}editor*/)return;
    const reader=liveReader,addr=reader.prepare(bytes.length);
    new Uint8Array(reader.memory.buffer,addr,bytes.length).set(bytes);
    /*editor{*/if(tables&&text.includes('|')){
      const start=reader.tables();
      if(start)return tablePieces(text,key,links,new DataView(reader.memory.buffer.slice(start,start+reader.size())));
    }/*}else{*//*}editor*/
    const start=reader.parse(/*editor{*/links/*}else{*//*}editor*/);
    if(start){
      const view=new DataView(reader.memory.buffer,start,reader.size());
      const decode=new TextDecoder(),children=[];
      for(let pos=0;pos<view.byteLength;){
        const flags=view.getUint8(pos),weight=view.getUint16(pos+1,true);
        const scale=view.getFloat32(pos+3,true),len=view.getUint32(pos+7,true);
        pos+=11;
        /*editor{*/const a=view.getInt32(pos,true),b=view.getInt32(pos+4,true);
        pos+=8;
        let link;
        if(links===2){
          const size=view.getUint32(pos,true);pos+=4;
          if(size)link=markdownLink(decode.decode(new Uint8Array(view.buffer,start+pos,size)));
          pos+=size;
        }/*}else{*//*}editor*/
        let style='white-space:pre-wrap;';
        if(weight)style+='font-weight:'+weight+';';
        if(scale!==1)style+='font-size:'+scale+'em;';
        if(flags&1)style+='font-style:italic;';
        if(flags&2)style+='font-family:monospace;';
        if(flags&4)style+='text-decoration:line-through;';
        children.push({tag:/*editor{*/link?'a':/*}else{*//*}editor*/'span',key:'m'+/*editor{*/(link?'a':'')+/*}else{*//*}editor*/children.length+'-'+key,attrs:{style/*editor{*/,...link/*}else{*//*}editor*/},
          /*editor{*/range:a<0?[]:[a,b],/*}else{*//*}editor*/text:decode.decode(new Uint8Array(view.buffer,start+pos,len))});
        pos+=len;
      }
      return children;
    }
  }catch{readerUnavailable();}
}
