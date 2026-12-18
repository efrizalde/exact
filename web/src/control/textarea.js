function writeTextarea(n,value){
  const old=n.value;
  if(old===value)return;
  if(n!==n.ownerDocument?.activeElement||!old||(n.localName!=='textarea'&&!/^(text|search|url|tel|password)$/.test(n.type))||typeof n.setRangeText!=='function'){n.value=value;return;}
  if(n.localName==='input')value=value.replace(/[\r\n]/g,'');
  let start=0,end=old.length,to=value.length;
  while(start<end&&old[start]===value[start])start++;
  while(end>start&&to>start&&old[end-1]===value[to-1]){
    end--;
    to--;
  }
  const {selectionStart,selectionEnd,selectionDirection}=n;
  const carry=p=>p<=start?p:to+Math.max(0,p-end);
  n.setRangeText(value.slice(start,to),start,end);
  n.setSelectionRange(carry(selectionStart),carry(selectionEnd),selectionDirection);
}
