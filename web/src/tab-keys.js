/*fragment{*/r/*}else{*/document/*}fragment*/.addEventListener("keydown",e=>{
/*fragment{*/const document=r.getRootNode();/*}else{*//*}fragment*/
let i=["ArrowUp","ArrowLeft","ArrowDown","ArrowRight"].indexOf(e.key);
if(i<0||e.defaultPrevented||e.exactTabs||e.shiftKey||e.altKey||e.metaKey||e.ctrlKey||e.isComposing||e.keyCode==229)return;
let n=e.target,p=/*roving{*/group(n)/*}else{*/n.closest?.("[role=tablist]")/*}roving*/;
if(!p||/*roving{*/!takes(p,i)/*}else{*/!(i%2)!=(p.ariaOrientation=="vertical")/*}roving*/||n!=document.activeElement||n.isContentEditable)return;
/*fragment{*/
if(!r.isConnected||!r.contains(p)||(n.closest('[data-exact-tabs]')??r.host)!==h)return;
e.exactTabs=1;
/*}else{*//*}fragment*/
/*guarded{*/if(p.hasAttribute('data-exact-key'))return;/*}else{*//*}guarded*/
/*roving{*/let m=members(p);/*}else{*/
let m=[...p.querySelectorAll("[role=tab]:is(button:enabled,a[href]):not(:scope [role=tablist] *,dialog:not([open]) *)")];
/*}roving*/
if(i<2!=(i%2&&getComputedStyle(p).direction=="rtl"))m.reverse();
for(let j=m.indexOf(n);j>=0;){
    let l=m[++j%m.length];
    if(l==n)return;
    if(/*roving{*/eligible(l)/*}else{*/!p.contains(l.closest("[aria-disabled=true],[inert]"))&&l.checkVisibility({visibilityProperty:1})&&[...l.getClientRects()].some(r=>r.width*r.height)/*}roving*/){
        l.focus();
        if(l==document.activeElement)/*roving{*/{
            e.preventDefault();
            if(rules[p.role].press)l.click();
        }/*}else{*/e.preventDefault();/*}roving*/
        return
    }
}
});
