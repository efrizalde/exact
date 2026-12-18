function writeTextarea(n,value){
  const old=n.value;
  if(old===value)return;
  if(n!==n.ownerDocument?.activeElement||!old||(n.localName!=='textarea'&&!/^(text|search|url|tel|password)$/.test(n.type))||typeof n.setRangeText!=='function'){n.value=value;return;}
  if(value&&n.localName==='input')value=value.replace(/[\r\n]/g,'');
  let i=0,end=old.length,to=value.length;
  while(i<end&&old[i]===value[i])i++;
  while(end>i&&to>i&&old[end-1]===value[to-1]){
    end--;
    to--;
  }
  const {selectionStart,selectionEnd,selectionDirection}=n;
  const carry=p=>p<=i?p:to+Math.max(0,p-end);
  n.setRangeText(to>i?value.slice(i,to):'',i,end);
  n.setSelectionRange(carry(selectionStart),carry(selectionEnd),selectionDirection);
}
