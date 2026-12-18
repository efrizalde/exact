const doc=root.getRootNode();
const groups=Object.keys(rules).map(r=>'[role='+r+']').join(',');
const group=n=>n.closest?.(groups);
const mount=root.nodeType===1?root:null;
function takes(p,i){
    const {axis,orient}=rules[p.role];
    return axis&&(axis==='both'||!(i%2)===(axis==='vertical'||orient&&p.ariaOrientation==='vertical'));
}
function members(p){
    const {selector,direct}=rules[p.role];
    return [...p.querySelectorAll('button,a[href]')].filter(n=>
        (direct?n.parentNode:group(n))===p&&n.matches(selector));
}
const eligible=n=>!n.closest(':disabled,[inert],[aria-disabled=true],dialog:not([open])')&&
    n.checkVisibility({visibilityProperty:1})&&[...n.getClientRects()].some(r=>r.width*r.height);
const state=new WeakMap();
let focused=doc.activeElement;
function update(p){
    if(!p?.isConnected||!root.contains(p)||p.hasAttribute('data-exact-key')||
        p.closest('[data-exact-tabs]')!==mount)return;
    const all=members(p),live=new Set(all.filter(eligible)),active=doc.activeElement;
    const prev=state.get(p),old=prev?.stop;
    const lost=old&&old===focused&&!live.has(old);
    const take=lost&&(!active||active===doc.body||active===old);
    let stop=live.has(active)?active:null;
    if(!stop&&p.role==='toolbar')stop=all.find(n=>live.has(n)&&n.tabIndex===0);
    if(!stop&&old){
        const i=prev.all.indexOf(old);
        stop=live.has(old)?old:prev.all.slice(i+1).find(n=>live.has(n))||
            prev.all.slice(0,i).reverse().find(n=>live.has(n));
    }
    stop??=all.find(n=>live.has(n)&&(n.ariaSelected==='true'||n.ariaChecked==='true'))||live.values().next().value;
    state.set(p,{all,stop});
    for(const n of all){
        const index=n===stop?0:-1;
        if(n.tabIndex!==index)n.tabIndex=index;
    }
    if(lost)focused=null;
    if(take)stop?.focus();
}
root.addEventListener('focusin',e=>{
    focused=e.target;
    update(group(focused));
});
root.addEventListener('focusout',e=>{
    if(e.relatedTarget)focused=null;
    else queueMicrotask(()=>{
        if(focused===e.target&&eligible(focused))focused=null;
    });
});
function scan(node,dirty){
    if(node.matches?.(groups))dirty.add(node);
    node.querySelectorAll?.(groups).forEach(p=>dirty.add(p));
}
new MutationObserver(records=>{
    const dirty=new Set();
    for(const {target,addedNodes,attributeName} of records){
        const p=group(target);
        if(p)dirty.add(p);
        for(const n of addedNodes)scan(n,dirty);
        if(attributeName&&!p&&target.childElementCount)scan(target,dirty);
    }
    dirty.forEach(update);
}).observe(root,{subtree:true,childList:true,attributeFilter:['role','disabled','aria-disabled','inert','open','hidden','tabindex','style','class']});
root.addEventListener('toggle',e=>e.target.querySelectorAll(groups).forEach(update),true);
root.querySelectorAll(groups).forEach(update);
