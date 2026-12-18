// Send UTF-8 text to the shared Markdown engine. Its ranges are UTF-16.
function editorFacts(node,command='',arg=''){
  if(!liveReader?.edit)return;
  const encode=new TextEncoder(),source=encode.encode(node.value),name=encode.encode(command),value=encode.encode(arg);
  const split=source.length+name.length,total=split+value.length;
  const at=liveReader.prepare(total);
  if(!at)return;
  const bytes=new Uint8Array(liveReader.memory.buffer,at,total);
  bytes.set(source);bytes.set(name,source.length);bytes.set(value,split);
  const result=liveReader.edit(node.selectionStart,node.selectionEnd,source.length,split);
  if(result)return JSON.parse(new TextDecoder().decode(new Uint8Array(liveReader.memory.buffer,result,liveReader.size())));
}
function formatEditor(node,name,arg){
  if(!node.hasAttribute('data-exact-editor')||node.readOnly||node.disabled||node.composing||node._eventComposing)return;
  const edit=editorFacts(node,name,arg);
  if(!edit?.replacements?.length)return;
  const source=node.value,parts=[];
  let at=0;
  for(const [from,to,replacement] of edit.replacements){
    parts.push(source.slice(at,from),replacement);
    at=to;
  }
  parts.push(source.slice(at));
  replaceEditor(node,parts.join(''),edit.selection,edit.replacements[0][0],at);
  return true;
}
// insertText can issue an input for every line and break. Insert one text
// fragment where supported. HTML can lose a final newline or a null.
function insertLines(text){
  if(text.endsWith('\n')||text.includes('\0'))return;
  const span=document.createElement('span');
  span.textContent=text;
  try{return document.execCommand?.('insertHTML',false,span.innerHTML)}
  catch{return false}
}
function replaceEditor(node,text,[start,end],first,last){
  if(node.maxLength>=0&&text.length>node.maxLength)return;
  node.focus({preventScroll:true});
  if(document.activeElement!==node)return;
  if(node._styled)return node._styled.replace(text,start,end);
  // Native undo restores this range. Keep untouched text outside it.
  node.setSelectionRange(first,last);
  const insert=text.slice(node.selectionStart,text.length-(node.value.length-node.selectionEnd));
  const multiline=insert!=='\n'&&insert.includes('\n');
  let inserted=false;
  function select(e){
    if(e.target!==node)return;
    inserted=true;
    if(multiline)e.stopPropagation();
    else node.setSelectionRange(start,end);
  }
  window.addEventListener('input',select,true);
  try{
    if(!multiline||!insertLines(insert))document.execCommand?.('insertText',false,insert);
  }finally{window.removeEventListener('input',select,true)}
  if(inserted&&!multiline)return;
  if(node.value!==text)node.value=text;
  node.setSelectionRange(start,end);
  node.dispatchEvent(new InputEvent('input',{bubbles:true,inputType:'insertReplacementText',data:insert}));
}

// Run after the field's own key handler so an app can cancel any shortcut.
function editorKey(e){
  if(e.defaultPrevented||e.isComposing||e.keyCode===229||e.altKey)return;
  const mod=e.ctrlKey!==e.metaKey,key=e.key.toLowerCase();
  const command=mod?(e.shiftKey?(key==='x'&&'strike'):(key==='b'?'bold':key==='i'&&'italic')):
    !e.ctrlKey&&key==='enter'&&(e.shiftKey?'newline':editorReturn(e.target));
  if(command&&formatEditor(e.target,command))e.preventDefault();
}
function editorReturn(field){
  return field.dataset.markdownParagraphs==='true'?'paragraph':'newline';
}
// A virtual keyboard may send a textarea line break without a key event.
function editorBreak(e){
  if(!e.cancelable||e.defaultPrevented||e.isComposing)return;
  if(e.inputType!=='insertParagraph'&&e.inputType!=='insertLineBreak')return;
  if(formatEditor(e.target,editorReturn(e.target)))e.preventDefault();
}
r.addEventListener('focusin',e=>{
  if(!e.target.hasAttribute('data-exact-editor'))return;
  e.target.addEventListener('keydown',editorKey);
  e.target.addEventListener('beforeinput',editorBreak);
},true);
