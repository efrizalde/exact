export const shopSizes=[0,64,256,1024];
export const shopActions=['tab','other','reply','open','edit','append'];
// A reply can cause a native navigation notification. The zero-row edit is
// empty; the zero-row product open uses the root product control.
export function shopFailures(rows,sizes=shopSizes,actions=shopActions){
  if(rows.length!==sizes.length*actions.length||sizes.some(n=>actions.some(action=>rows.filter(r=>r.n===n&&r.action===action).length!==1)))throw Error('one accepted shop reading per action and size required');
  const failures=[];
  for(const r of rows){
    const fail=(law,actual,bound)=>failures.push({law,n:r.n,action:r.action,actual,bound});
    if(r.derives>(r.action==='append'?1:0))fail('fields',r.derives,0);
    if(r.calls>(r.action==='append'?r.n+4:0))fail('pure',r.calls,r.action==='append'?r.n+4:0);
    if(r.parses>(r.action==='append'?4:0))fail('numbers',r.parses,r.action==='append'?4:0);
    if(r.leafWork>(r.action==='append'?16*(r.n+4)+256:64*(r.action==='reply'?3:1)))fail('scopes',r.leafWork,64);
    if(r.replyVisits>(r.action==='append'?3*(r.n+4)+1:r.action==='reply'?3:0))fail('numbers',r.replyVisits,0);
    const nativeBound=r.action==='append'?160:r.action==='open'?96:r.action==='edit'?12:24*(r.action==='reply'?3:1);
    if(r.domCalls>nativeBound)fail('writes',r.domCalls,nativeBound);
    if(r.action==='edit'&&r.patchRows>4)fail('scopes',r.patchRows,4);
    if(r.action==='append'&&(r.scopeOps>32*(r.n+4)+128||r.cacheVisits>16*(r.n+4)+64))fail('scopes',{ops:r.scopeOps,cacheVisits:r.cacheVisits},32*(r.n+4)+128);
    if(r.action!=='append' &&(r.scopeOps>128||r.cacheVisits>24*(r.action==='reply'?3:1)))fail('scopes',{ops:r.scopeOps,cacheVisits:r.cacheVisits},128);
    if(r.scopes>(r.action==='append'?48+8*4:48))fail('scopes',r.scopes,48);
    if(r.bindings>(r.action==='append'?48:16))fail('bindings',r.bindings,16);
    const writeBound=r.action==='append'||r.action==='open'?96:r.action==='edit'?1:8;
    if(r.writes>writeBound)fail('writes',r.writes,writeBound);
    if(r.turns>(r.action==='reply'?3:r.action==='append'?2:1))fail('turns',r.turns,1);
  }
  return failures;
}
