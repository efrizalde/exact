/*route-scroll{*/addEventListener('pagehide',()=>historyEntry().getState()?.scope===routeScope&&routeCapture());/*}else{*//*}route-scroll*/
/*continuation{*//*}else{*/navigation.addEventListener('navigate',/*private-rows{*/e=>{if(e.navigationType!=='replace'||!e.destination.sameDocument)routeCapture(e);}/*}else{*/routeCapture/*}private-rows*/);/*}continuation*/
/*native-pop{*//*owner-kept{*//*}else{*//*recent-push{*/let recentPush;
/*}else{*//*}recent-push*//*}owner-kept*/function routeTarget([id,,path]){
  const at=historyEntry().index,url=location.origin+path;
/*owner-kept{*//*}else{*//*recent-push{*/  if(at>0&&recentPush?.visit===id&&recentPush.entry.index===at-1&&recentPush.entry.url?.split('#',1)[0]===url)
    return recentPush.entry;
/*}else{*//*}recent-push*//*}owner-kept*/  return navigation.entries().findLast(e=>{
    const state=e.index<at&&/*shell-travel{*/e.url?.split(/[?#]/,1)[0]===url.split('?',1)[0]/*}else{*/e.url?.split('#',1)[0]===url/*}shell-travel*/&&(e.getState());
    return state?.scope===routeScope&&state.router?.stack.at(-1)[0]===id;
  });
}/*}else{*//*}native-pop*/
function routeCommit(){publishing++;try{if(publishing>1)return;
  /*saved-router{*/if(published&&nav.next<published.next){const next=published.next;nav=/*tabs{*/routeShape({tabs:nav.tabs,tab:nav.tab,next})/*}else{*/{...nav,next}/*}tabs*/;}/*}else{*//*}saved-router*/
  if(published&&published.stack.at(-1)!==routeTop()&&(traversing===true||nav.stack.length<published.stack.length/*tabs{*/&&nav.tab===published.tab/*}else{*//*}tabs*//*route.blur*/))routeFocus();const old=published?.stack||[],now=nav.stack,top=now.at(-1),prev=old.at(-1),url=top[2]/*continuation{*//*}else{*//*route-scroll{*/,place=published||current()!==fresh/*}else{*//*}route-scroll*//*}continuation*/;
  const /*tabs{*/tabChanged=published?.tab!==nav.tab,/*}else{*//*}tabs*/changed=/*tabs{*/tabChanged||/*}else{*//*}tabs*/prev?.[0]!==top[0]||prev?.[2]!==url/*stack-hash{*/||prev?.[5]!==top[5]/*}else{*//*}stack-hash*/;
  /*native-pop{*/const target=!traversing&&/*tabs{*/!tabChanged&&/*}else{*//*}tabs*/changed&&now.length<old.length&&(pending||routeTarget(top));
  if(target||pending&&!traversing&&!changed&&prev===top){
    if(!pending)routePop(target);
  }else /*}else{*//*}native-pop*/{/*continuation{*/
    if(traversing==='install')traversing='stamp';
    /*}else{*//*}continuation*/stamp(
    (changed/*native-pop{*/||pending&&prev!==top/*}else{*//*}native-pop*//*continuation{*/||traversing===true/*}else{*//*}continuation*//*redirect{*/||traversing&&nav!==published/*}else{*//*}redirect*/)&&(published&&!traversing||routeAddress()!==url)&&url,
    published&&!traversing&&/*shell-travel{*/(routeOpened.has(now)||/*}else{*//*}shell-travel*//*tabs{*/(tabChanged||/*}else{*//*}tabs*//*stack-prefix{*/(now.length>old.length&&old.every((e,i)=>e[0]===now[i][0])/*split-push{*/||routeSplitPush/*}else{*//*}split-push*/)/*}else{*/(old.length<now.length/*split-push{*/||routeSplitPush/*}else{*//*}split-push*/)/*}stack-prefix*//*tabs{*/)/*}else{*//*}tabs*//*shell-travel{*/)/*}else{*//*}shell-travel*/);/*split-push{*/routeSplitPush=false;/*}else{*//*}split-push*//*native-pop{*/pending=null;/*}else{*//*}native-pop*/}
/*continuation{*/if(traversing==='stamp'){
  traversing='install';
  patch(r,prepared);
}/*}else{*//*}continuation*/
