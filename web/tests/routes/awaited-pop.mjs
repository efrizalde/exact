import assert from 'node:assert/strict';
import {once} from '../support/differential.mjs';

// Hold the app's requests, then deliver them through Chromium's Navigation API.
function holdRequests() {
  const traverse = navigation.traverseTo.bind(navigation);
  const update = navigation.updateCurrentEntry.bind(navigation);
  const requests = [], replace = history.replaceState;
  const nativeTransition = Object.getOwnPropertyDescriptor(Navigation.prototype, 'transition').get;
  let active, requested = 0;
  Object.defineProperty(navigation,'transition',{configurable:true,get(){
    return nativeTransition.call(this) ?? active?.transition ?? null;
  }});
  matrix.recordWrites = 0;
  navigation.updateCurrentEntry = change => { matrix.recordWrites++; update(change); };
  navigation.traverseTo = (key, options) => {
    const committed = Promise.withResolvers(), finished = Promise.withResolvers();
    active = {key,options,committed,finished,transition:{finished:finished.promise}};
    requests.push(active);
    requested++;
    return {committed:committed.promise, finished:finished.promise};
  };
  matrix.pendingRequests = () => requests.length;
  matrix.requestCount = () => requested;
  matrix.drop = () => { active = null; };
  matrix.reject = (index = 0) => {
    const request = requests[index];
    if (active === request) active = null;
    request.committed.reject(Error('held traversal refused'));
    request.finished.reject(Error('held traversal refused'));
  };
  matrix.failReplace = enabled => {
    history.replaceState = enabled ? () => { throw Error('held replacement refused'); } : replace;
  };
  matrix.deliver = async (index = 0, {duplicate, swallow} = {}) => {
    const request = requests[index];
    if (!request) return false;
    if (!duplicate) requests.splice(index, 1);
    if (active === request) active = null;
    matrix.swallowReceipt = swallow;
    try {
      const result = traverse(request.key, request.options);
      result.committed.then(request.committed.resolve,request.committed.reject);
      result.finished.then(request.finished.resolve,request.finished.reject);
      await result.committed;
      await result.finished.catch(() => {});
    } finally { matrix.swallowReceipt = false; }
    return true;
  };
  matrix.observe = () => [location.pathname, matrix.text('route'),
    navigation.currentEntry.getState()?.router?.stack.at(-1)[2] ?? null];
}

async function popHistoryWork(page, size, mode) {
  const work = await page.evaluate(`(async()=>{
    for(let i=0;i<${size};i++)matrix.node(i%2?'alternate':'push').click();
    (${holdRequests})();
    const start=performance.now();
    matrix.node('back').click();
    const writes=matrix.recordWrites,receipts=matrix.traversalTiming.length,calls=matrix.calls.length;
    for(let i=1;i<${size};i++)matrix.node('back').click();
    const requested=matrix.requestCount();
    if(requested!==1)return {requested};
    if(${size}>1)await matrix.deliver();
    const intermediate={writes:matrix.recordWrites-writes,row:matrix.text('retained')};
    const read=NavigationHistoryEntry.prototype.getState;
    let reads=0;
    NavigationHistoryEntry.prototype.getState=function(){reads++;return read.call(this);};
    try{
      while(matrix.pendingRequests())await matrix.deliver();
    }finally{NavigationHistoryEntry.prototype.getState=read;}
    return {reads,intermediate,requested,traversals:matrix.requestCount(),settled:matrix.observe(),row:matrix.text('retained'),
      writes:matrix.recordWrites-writes,receipts:matrix.traversalTiming.length-receipts,
      historyWrites:matrix.calls.length-calls,
      ms:performance.now()-start,errors:matrix.errors};
  })()`);
  console.info('HISTORY_POP_WORK',JSON.stringify({mode,size,...work}));
  const {ms,reads,...effects} = work;
  assert.equal(effects.requested,1,'a burst submits one initial traversal');
  assert.equal(reads,1,'the final authored Back receipt decodes its destination once');
  assert.deepEqual(effects,{intermediate:{writes:0,row:`0:${size}`},settled:['/','/','/'],
    row:`0:${size}`,requested:1,traversals:Math.min(2,size),writes:1,receipts:Math.min(2,size),historyWrites:0,errors:[]},'queued receipts publish once across the awaited window');
}

async function awaitedPop(page, kind, {click, toolbar, wait}) {
  await click(page, 'push');
  await click(page, 'alternate');
  if (kind === 'native') {
    await page.evaluate("matrix.holdBack(); matrix.node('back').click()");
    assert.equal(await wait(page, 'matrix.held?.started'), true, 'the browser holds the requested pop');
    const actual = await page.evaluate(`(async()=>{
      const [root,detail]=navigation.entries();
      await navigation.traverseTo(root.key).committed;
      const aborted=matrix.held.signal.aborted, settled=location.pathname;
      matrix.held.release();
      await navigation.traverseTo(detail.key).committed;
      return [aborted,settled,location.pathname,matrix.text('route'),
        navigation.currentEntry.getState().router.stack.at(-1)[2],matrix.errors];
    })()`);
    assert.deepEqual(actual, [true,'/','/detail','/detail','/detail',[]],
      'later Forward reconciles the aborted pop destination');
    return;
  }
  await page.evaluate(`(${holdRequests})()`);
  await click(page, 'back');
  const observe = () => page.evaluate('matrix.observe()');
  const deliver = () => page.evaluate('matrix.deliver()');
  assert.deepEqual(await observe(), ['/alternate','/detail','/alternate'], 'first request leaves the source entry stamped as it was');
  if (kind === 'two') {
    const before = await page.evaluate("navigation.entries()[1].getState().router");
    await click(page, 'back');
    await deliver();
    assert.deepEqual(await observe(), ['/detail','/','/detail'], 'intermediate receipt runs no turn');
    assert.deepEqual(await page.evaluate('navigation.currentEntry.getState().router'), before, 'intermediate receipt writes no stamp');
    await deliver();
    assert.deepEqual(await observe(), ['/','/','/'], 'last receipt stamps the accepted router');
  } else if (kind === 'turn') {
    await page.evaluate("matrix.edit('independent')");
    assert.equal(await page.evaluate("matrix.text('edited')"), 'independent', 'independent input reaches the view');
    assert.deepEqual(await observe(), ['/alternate','/detail','/alternate'], 'ordinary turn writes no awaited stamp');
    await deliver();
    assert.deepEqual(await observe(), ['/detail','/detail','/detail'], 'last receipt stamps the accepted router');
  } else {
    if (kind === 'person') await toolbar(page, -2);
    else if (kind === 'link') await page.evaluate(`(async()=>{
      const result=navigation.navigate('/other');
      await result.finished;
    })()`);
    else await click(page, kind);
    const wanted = kind === 'person' ? '/' : ['link','other'].includes(kind) ? '/other' : '/alternate';
    assert.deepEqual(await observe(), [wanted,wanted,wanted], 'superseding navigation settles');
    await deliver();
    const settled = kind === 'person' ? '/detail' : wanted;
    assert.deepEqual(await observe(), [settled,settled,settled],
      'a late receipt does not undo the accepted route');
  }
  assert.deepEqual(await page.evaluate('matrix.errors'), []);
}

async function lateRejection(page) {
  const result = await page.evaluate(`(async()=>{
    const click=id=>matrix.node(id).click();
    click('push');click('alternate');
    (${holdRequests})();
    click('back');click('alternate');click('back');
    matrix.reject(0);
    await Promise.resolve();
    click('back');
    const submitted=matrix.requestCount();
    await matrix.deliver(1);
    if(matrix.pendingRequests()>1)await matrix.deliver(1);
    return [submitted,matrix.observe()];
  })()`);
  assert.deepEqual(result,[2,['/','/','/']],'an old rejection leaves the newer request to the same key pending');
}

async function doubleBack(page) {
  const result = await page.evaluate(`(async()=>{
    matrix.node('push').click(); matrix.node('alternate').click();
    (${holdRequests})();
    matrix.node('back-twice').click();
    const waiting=matrix.observe();
    while(matrix.pendingRequests())await matrix.deliver();
    return [waiting,matrix.observe(),matrix.requestCount()];
  })()`);
  assert.deepEqual(result,[['/alternate','/','/alternate'],['/','/','/'],1],
    'two Back expressions publish one accepted view and one native request');
}

async function adverseReceipt(page, kind, {click, wait, toolbar}) {
  await click(page, 'push');
  if (kind==='refusal-restore') await page.evaluate("matrix.node('draft').focus(); matrix.node('scroll').scrollTop=170");
  await click(page, 'alternate');
  if (kind === 'host') {
    const result = await page.evaluate(`(()=>{
      navigation.updateCurrentEntry({state:{host:true}});
      matrix.edit('unchanged router');
      const state=navigation.currentEntry.getState();
      return [state.host,state.router?.stack.at(-1)[2]];
    })()`);
    assert.deepEqual(result,[true,'/alternate'],'host record changes invalidate the stamp');
    return;
  }
  if (kind === 'native-refusal') {
    const result = await page.evaluate(`(async()=>{
      const [root,,source]=navigation.entries();
      matrix.holdBack();
      matrix.node('back').click();
      while(!matrix.held?.started)await new Promise(r=>setTimeout(r,0));
      const refused=matrix.held;
      refused.release('first traversal refused');
      matrix.holdBack();
      const newer=navigation.traverseTo(root.key);
      while(!matrix.held?.started)await new Promise(r=>setTimeout(r,0));
      await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
      const held=[location.pathname,new URL(source.url).pathname];
      matrix.held.release();
      await newer.finished;
      return [held,location.pathname,matrix.text('route'),new URL(source.url).pathname];
    })()`);
    assert.deepEqual(result,[['/alternate','/alternate'],'/','/','/alternate'],
      'a refusal leaves the source intact while a newer native traversal is held');
    return;
  }
  await page.evaluate(`(${holdRequests})()`);
  if (kind==='traverse-throws') await page.evaluate(
    "navigation.traverseTo=()=>{throw new DOMException('traversal refused','InvalidStateError')}");
  await click(page, 'back');
  const evaluate = expression => page.evaluate(expression);
  if (kind==='traverse-throws') {
    assert.equal(await wait(page,"location.pathname==='/detail'"),true,'a synchronously refused traversal settles');
    assert.deepEqual(await evaluate('matrix.observe()'),['/detail','/detail','/detail']);
    assert.deepEqual(await evaluate('matrix.errors'),[]);
    return;
  }
  if (kind === 'missed') {
    const recordedNext = () => evaluate('navigation.entries()[1].getState().router.next');
    const next = await recordedNext();
    await evaluate('matrix.deliver(0,{swallow:true})');
    assert.equal(await recordedNext(),next+1,'a swallowed receipt stamps the accepted router');
    await evaluate("matrix.edit('after missed receipt')");
    assert.deepEqual(await evaluate('matrix.observe()'), ['/detail','/detail','/detail'],
      'a swallowed receipt ends the wait');
    return;
  }
  if (kind === 'dropped') {
    await evaluate('matrix.drop()');
    await evaluate("matrix.edit('after dropped request')");
    assert.deepEqual(await evaluate('matrix.observe()'), ['/alternate','/alternate','/alternate'],
      'a dropped traversal reconciles the current entry');
    return;
  }
  if (kind === 'replace-throws') {
    await evaluate("matrix.failReplace(true); matrix.reject()");
    await evaluate('new Promise(resolve=>setTimeout(resolve,30))');
    await evaluate("matrix.failReplace(false); matrix.edit('after refusal')");
    assert.deepEqual(await evaluate('matrix.observe()'), ['/alternate','/alternate','/alternate'],
      'a rejected replacement releases the wait');
    assert.deepEqual(await evaluate('matrix.errors'), []);
    return;
  }
  if (kind === 'refusal-restore') {
    await evaluate(`(()=>{
      if(!navigation.entries()[1].getState().focus)throw Error('missing recorded opener');
      matrix.restores=0;
      const focus=HTMLElement.prototype.focus;
      HTMLElement.prototype.focus=function(options){
        if(options?.preventScroll)matrix.restores++;
        return focus.call(this,options);
      };
      matrix.reject();
    })()`);
    assert.equal(await wait(page,"location.pathname==='/detail'"),true,'the refused Back reaches its accepted address');
    const result = await evaluate(`(async()=>{
      await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
      return [matrix.restores,document.activeElement?.dataset.testid,matrix.node('scroll').scrollTop];
    })()`);
    assert.deepEqual(result,[1,'draft',170],'a refusal restores the destination exactly once');
    return;
  }
  if (kind === 'link') {
    await evaluate("const a=document.createElement('a'); a.href='/detail'; document.body.append(a); a.click()");
    assert.equal(await wait(page,"location.pathname==='/detail'"),true);
    assert.deepEqual(await evaluate('matrix.observe()'), ['/detail','/detail','/detail'], 'routed link ends the outstanding request');
    return;
  }
  await click(page, 'back');
  if (kind==='person-hit') {
    await toolbar(page,-1);
    assert.deepEqual(await evaluate('matrix.observe()'),['/detail','/detail','/detail'],
      'toolbar traversal to the first request reconciles the intermediate view');
    return;
  }
  await evaluate('matrix.deliver(1)');
  await evaluate('matrix.deliver()');
  await evaluate('matrix.deliver()');
  assert.deepEqual(await evaluate("navigation.entries().map(entry=>new URL(entry.url).pathname)"),
    ['/','/detail','/alternate'],'reversed delivery leaves every intermediate entry intact');
}

async function draftHistoryWork(page, size, mode) {
  await page.evaluate(`(() => {
    matrix.node('draft').focus();
    const calls = matrix.calls.length, native = navigation.updateCurrentEntry;
    let records = 0;
    navigation.updateCurrentEntry = function(...args) { records++; return native.apply(this,args); };
    const start = performance.now();
    matrix.draftWork = () => {
      navigation.updateCurrentEntry = native;
      return {calls:matrix.calls.length-calls,records,ms:performance.now()-start,
        size:document.querySelectorAll('[data-testid=retained]').length,edit:matrix.text('edited'),
        edits:matrix.text('edits'),url:location.pathname,view:matrix.text('route')};
    };
  })()`);
  await page.call('Input.insertText',{text:'x'});
  const work = await page.evaluate('matrix.draftWork()');
  console.info('HISTORY_DRAFT_WORK', JSON.stringify({mode,...work}));
  assert.deepEqual([work.size,work.edit,work.edits,work.url,work.view], [size,'x','1','/','/']);
  assert.deepEqual([work.calls,work.records], [0,0], 'unrelated draft turn writes no history');
  assert.deepEqual(await page.evaluate('matrix.errors'), []);
}

async function keptHistoryWork(page, size, mode) {
  const work = await page.evaluate(`(() => {
    matrix.node('password').focus();
    const calls=matrix.calls.length,native=navigation.updateCurrentEntry;
    let records=0;
    navigation.updateCurrentEntry=function(...args){records++;return native.apply(this,args);};
    const edit=(id,value)=>{
      const field=matrix.node(id),before=records,start=performance.now();
      field.value=value;
      field.dispatchEvent(new InputEvent('input',{bubbles:true,data:value}));
      return {records:records-before,ms:performance.now()-start,value:matrix.text(id==='password'?'draft-model':'ordinary-model')};
    };
    try {
      return {edits:[edit('password','private'),edit('ordinary','kept'),edit('ordinary','kept')],
        kept:Object.hasOwn(navigation.currentEntry.getState(), 'kept'),calls:matrix.calls.length-calls};
    }finally{navigation.updateCurrentEntry=native;}
  })()`);
  console.info('HISTORY_KEPT_WORK',JSON.stringify({mode,size,...work}));
  assert.deepEqual([work.kept,work.calls],[false,0]);
  assert.deepEqual(work.edits.map(e=>e.value),['private','kept','kept']);
  assert.deepEqual(work.edits.map(e=>e.records),[0,0,0],'root slots write no history');
  assert.deepEqual(await page.evaluate('matrix.errors'),[]);
}

async function supersededDraft(page) {
  const click = id => page.evaluate(`matrix.node(${JSON.stringify(id)}).click()`);
  await click('next');
  await click('third');
  await page.evaluate(`(${holdRequests})()`);
  await click('to-b');
  await click('increment');
  await click('third');
  await page.evaluate('matrix.reject()');
  await click('to-b');
  await page.evaluate('matrix.deliver(1)');
  const read = () => page.evaluate(`[location.pathname,matrix.text('value')]`);
  assert.deepEqual(await read(),['/items/b','1'],'the root edit survives a superseded traversal');
  await page.reload();
  assert.deepEqual(await read(),['/items/b','0'],'reload initializes the root slot');
}

async function receiptPresentation(page, kind, {frame}, mode) {
  const read = () => page.evaluate(`({ ...matrix.read(),
    entry:navigation.currentEntry.getState().router.stack.at(-1)[2],
    ahead:navigation.entries().length-navigation.currentEntry.index-1 })`);
  await page.evaluate(`history.scrollRestoration='manual'; matrix.node('push').click()`);
  await frame(page);
  await page.evaluate(`matrix.node('draft').focus({preventScroll:true}); matrix.node('scroll').scrollTop=180;
    scrollTo(0,240); matrix.node('alternate').click();`);
  await frame(page);
  const arriving = `navigation.entries().find(e=>new URL(e.url).pathname==='/detail')?.getState()`;
  const saved = await page.evaluate(arriving);
  assert.ok(saved.focus.length > 0 && saved.scroll.nodes.some(([, , y]) => y === 180),
    'the arriving entry has another visit’s focus and scroll');
  await page.evaluate(`matrix.retiredPane=matrix.node('scroll');`);
  await page.evaluate(`(${holdRequests})(); matrix.node('back').click();`);
  if (mode === 'dev') assert.deepEqual(await page.evaluate('document.body.routeCheck.frame().removed'), []);
  await page.evaluate(`matrix.node('${kind}').click();
    if (matrix.node('notice').open) matrix.node('notice').close();`);
  await frame(page);
  if (mode === 'dev') {
    const retired = await page.evaluate('document.body.routeCheck.frame().removed');
    const detail = saved.router.stack.at(-1)[0];
    assert.deepEqual(retired, kind === 'replace' ? [detail,detail+1] : [detail+1],
      'the push retires the popped visit and Replace also retires the detail');
  }
  await page.evaluate(`matrix.node('bump').focus({preventScroll:true});
    matrix.node('scroll').scrollTop=75; scrollTo(0,110);`);
  const before = await read();
  assert.deepEqual([before.active,before.scroll,before.window], ['bump',75,[0,110]]);
  assert.equal(await page.evaluate('matrix.deliver()'), true, 'the browser delivers the held request');
  await frame(page);
  const after = await read();
  console.info('HISTORY_RECEIPT_PRESENTATION', JSON.stringify({mode,kind,before,after}));
  const route = '/alternate';
  assert.deepEqual([after.url,after.view,after.entry], [route,route,route], 'the receipt writes the accepted entry');
  assert.equal(await page.evaluate('matrix.retiredPane.isConnected'), false, 'the old visit’s pane remains retired');
  assert.deepEqual([after.active,after.scroll,after.window], [before.active,before.scroll,before.window],
    'a superseded receipt keeps focus and manual scroll');
  assert.equal(after.ahead, kind === 'replace' ? 1 : 0);
  if (kind === 'alternate') assert.deepEqual(await page.evaluate(arriving), saved,
    'the corrective push preserves the arriving entry’s record');
  if (mode === 'dev') assert.deepEqual(await page.evaluate('document.body.routeCheck.frame().removed'), []);
  assert.deepEqual(await page.evaluate('matrix.errors'), []);
}

async function receiptScalar(page, kind, {frame}) {
  const click = id => page.evaluate(`matrix.node(${JSON.stringify(id)}).click()`);
  const read = () => page.evaluate(`[location.pathname,matrix.text('route'),matrix.text('value'),
    Object.hasOwn(navigation.currentEntry.getState(), 'visitState')||Object.hasOwn(navigation.currentEntry.getState(), 'kept')]`);
  await click('next');
  await click('increment');
  await click('third');
  await page.evaluate(`(${holdRequests})()`);
  await click('to-b');
  await click('increment');
  await click(kind);
  await click('increment');
  const url = kind === 'third' ? '/items/c' : '/items/d';
  const expected = [url,url,'3',false];
  assert.deepEqual(await read(), expected, 'accepted turns update the document root value');
  assert.equal(await page.evaluate('matrix.deliver()'), true);
  await frame(page);
  assert.deepEqual(await read(), expected, 'the corrective receipt preserves the root value and stamps no values');
  await page.reload();
  await frame(page);
  assert.deepEqual(await read(), [url,url,'0',false], 'reload starts the root value from its declaration');
  assert.deepEqual(await page.evaluate('matrix.errors'), []);
}

async function receiptWork(page, size, first, second, back, move) {
  const work = await page.evaluate(`(async()=>{
    const click=id=>matrix.node(id).click();
    matrix.fillHistory(${size} - ${move === 'replace' ? 2 : 3});
    click(${JSON.stringify(first)}); click(${JSON.stringify(second)});
    (${holdRequests})();
    click(${JSON.stringify(back)}); click(${JSON.stringify(move)});
    if(matrix.node('notice')?.open)matrix.node('notice').close();
    const entries=navigation.entries().length, from=location.pathname, historyCalls=matrix.calls.length;
    const originalSome=Array.prototype.some;
    let visits=0, stacks=0, writes=[];
    Array.prototype.some=function(match,receiver){
      if(matrix.calls.length!==historyCalls)return originalSome.call(this,match,receiver);
      const row=this[0];
      if(typeof row?.[0]==='string'&&Number.isInteger(row[1]?.[0]?.[0]))
        return originalSome.call(this,(...args)=>{ stacks++; return match.apply(receiver,args); });
      if(Number.isInteger(row?.[0])&&typeof row[2]==='string')
        return originalSome.call(this,(...args)=>{ visits++; return match.apply(receiver,args); });
      return originalSome.call(this,match,receiver);
    };
    const update=navigation.updateCurrentEntry;
    navigation.updateCurrentEntry=function(change){ writes.push([location.pathname,navigation.currentEntry.key]); return update.call(this,change); };
    matrix.padHistory=${size}; matrix.enumerations=matrix.historicalReads=0;
    const start=performance.now();
    try { await matrix.deliver(); } finally {
      Array.prototype.some=originalSome;
      navigation.updateCurrentEntry=update; matrix.padHistory=0;
    }
    return {entries,from,url:location.pathname,view:matrix.text('route'), enumerations:matrix.enumerations,
      historicalReads:matrix.historicalReads,visits,stacks,writes,historyCalls:matrix.calls.length-historyCalls,
      ms:performance.now()-start};
  })()`);
  console.info('HISTORY_SUPERSEDED_RECEIPT_WORK',JSON.stringify({size,move,...work}));
  assert.deepEqual([work.enumerations,work.historicalReads], [0,0], 'superseded receipt reads no retained history');
  assert.equal(work.url,work.from, 'the receipt settles the accepted URL');
  assert.equal(work.view,work.url, 'the receipt leaves the accepted view visible');
  assert.ok(work.visits > 0 && work.visits <= 4, 'one liveness test visits at most four live visits');
  assert.ok(work.stacks <= 2,'liveness tests at most the two declared stacks');
  assert.equal(work.entries,size,'the browser has the stated retained history size');
  assert.equal(work.historyCalls,1,'the receipt makes one URL write');
  assert.ok(work.writes.length<=3,'the receipt and platform departure captures write at most three records');
}

async function compoundStamp(page) {
  await page.evaluate("matrix.changeArray=true; matrix.node('increment').click()");
  assert.equal(await page.evaluate("matrix.text('value')"),'7','the ordinary turn presents the in-place edit');
  await page.reload();
  assert.notEqual(await page.evaluate("matrix.text('value')"),'7','reload initializes the compound root slot');
}

async function entryRecordWork(page, size, scroll, mode) {
  const work = await page.evaluate(`(async()=>{
    // Focusing the field can start a deferred release session and stamp its first entry.
    const field=matrix.node('draft');
    field.focus();
    const nativeRead=NavigationHistoryEntry.prototype.getState;
    const nativeWrite=navigation.updateCurrentEntry;
    let reads=0;
    const writes=[];
    NavigationHistoryEntry.prototype.getState=function(){reads++;return nativeRead.call(this);};
    navigation.updateCurrentEntry=function(change){writes.push(change.state);return nativeWrite.call(this,change);};
    const start=performance.now();
    try{
      matrix.node('push').click();
      const capture={reads,writes:writes.length,focus:writes[0]?.focus?.length>0,scroll:!!writes[0]?.scroll};
      reads=0;
      await navigation.back().finished;
      await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
      return {capture,restore:{reads,focused:document.activeElement===field},rows:document.querySelectorAll('[data-testid="retained"]').length,
        route:location.pathname,ms:performance.now()-start};
    }finally{
      NavigationHistoryEntry.prototype.getState=nativeRead;
      navigation.updateCurrentEntry=nativeWrite;
    }
  })()`);
  console.info('HISTORY_ENTRY_RECORD',JSON.stringify({mode,size,...work}));
  assert.deepEqual([work.rows,work.route],[size,'/']);
  assert.deepEqual([work.capture.writes,work.capture.focus,work.capture.scroll],[2,true,scroll],
    'departure records focus and scroll together before stamping the new entry');
  assert.equal(work.restore.focused,true,'Back restores the recorded opener');
  assert.ok(work.capture.reads<=2, 'push decodes at most one record per entry');
  assert.ok(work.restore.reads<=3, 'Back shares its decoded entry records');
}

async function adjacentBack(page, change) {
  const result=await page.evaluate(`(async()=>{
    const field=matrix.node('draft');
    field.focus();
    const source=navigation.currentEntry;
    const state=source.getState();
    state.host='saved';
    const change=${JSON.stringify(change)};
    if(change==='visit')state.router.stack.at(-1)[0]+=100;
    if(change==='scope')state.scope+='other';
    navigation.updateCurrentEntry({state});
    matrix.node('push').click();
    if(change==='restore')dispatchEvent(new PageTransitionEvent('pageshow',{persisted:true}));
    if(change==='duplicate')history.pushState(null,'','/detail');
    if(change==='intervening')navigation.updateCurrentEntry({state:navigation.currentEntry.getState()});
    (${holdRequests})();
    matrix.enumerations=matrix.historicalReads=0;
    matrix.node('back').click();
    const counts=[matrix.enumerations,matrix.historicalReads,matrix.pendingRequests()];
    if(matrix.pendingRequests())await matrix.deliver();
    return {counts,path:location.pathname,same:source===navigation.currentEntry,
      host:navigation.currentEntry.getState().host,focus:document.activeElement===field};
  })()`);
  if(change==='visit'||change==='scope'){
    assert.deepEqual(result.counts,[1,1,0],'a foreign record cannot select a traversal');
    assert.equal(result.same,false);
  }else{
    assert.deepEqual(result.counts,change?[1,1,1]:[0,0,1],'an adjacent Back uses the last verified push');
    assert.equal(result.same,true);
    assert.equal(result.host,'saved');
    assert.equal(result.focus,true);
  }
  assert.equal(result.path,'/');
}

async function focusHistoryWork(page, mode) {
  const result = await page.evaluate(`(async()=>{
    matrix.node('draft').focus();
    const update=navigation.updateCurrentEntry;
    const writes=[];
    navigation.updateCurrentEntry=function(change){
      writes.push(location.pathname);
      return update.call(this,change);
    };
    async function visit(id, changes){
      const node=matrix.node(id);
      node.focus();
      const entry=navigation.currentEntry;
      if(changes)update.call(navigation,{state:{...entry.getState(),...changes}});
      writes.length=0;
      matrix.node('push').click();
      const capture=writes.slice();
      const saved=entry.getState();
      await navigation.back().finished;
      await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
      return {capture,focused:document.activeElement===node,focus:saved.focus,
        visit:saved.focusVisit,frame:saved.focusFrame,host:saved.host,
        clean:!('visitState' in saved||'kept' in saved)};
    }
    try{
      const first=await visit('draft');
      const same=await visit('draft',{host:'new'});
      const other=await visit('bump');
      const changed=await visit('bump',{focus:other.focus.map(()=>'missing'),host:'newer'});
      const stale=await visit('bump',{focusVisit:-1});
      const frame=await visit('bump',{focusFrame:99});
      const malformed=await visit('bump',{focus:{}});
      const legacy=await visit('bump',{visitState:['discard'],kept:{}});
      return {first,same,other,changed,stale,frame,malformed,legacy};
    }finally{navigation.updateCurrentEntry=update;}
  })()`);
  const {first,same,other,changed,stale,frame,malformed,legacy}=result;
  assert.deepEqual(first.capture,['/','/detail']);
  assert.deepEqual(same.capture,['/detail'],'repeat focus stamps only the destination');
  assert.equal(same.host,'new');
  for(const row of [other,changed,stale,frame,malformed,legacy]){
    assert.deepEqual(row.capture,['/','/detail'],'a changed departure must be recorded');
    assert.deepEqual(row.focus,other.focus);
    assert.equal(row.visit,first.visit);
    assert.equal(row.frame,first.frame);
  }
  assert.notDeepEqual(first.focus,other.focus);
  assert.equal(legacy.clean,true);
  assert.equal(changed.host,'newer');
  for(const row of Object.values(result))assert.equal(row.focused,true);
  console.info('HISTORY_FOCUS',JSON.stringify({mode,first:first.capture,same:same.capture}));
}

async function nativeDoubleBack(page, {click,wait}) {
  await click(page, 'push');
  await click(page, 'alternate');
  const point = await page.evaluate(`(()=>{
    const {x,y,width,height}=matrix.node('back').getBoundingClientRect();
    return {x:x+width/2,y:y+height/2};
  })()`);
  const gestures = [1,2].flatMap(clickCount=>['mousePressed','mouseReleased'].map(type=>
    page.call('Input.dispatchMouseEvent',{type,...point,button:'left',clickCount})));
  await Promise.all(gestures);
  assert.equal(await wait(page, "location.pathname==='/'"),true,'two native clicks go Back twice');
  const settled = await page.evaluate(`[location.pathname,matrix.text('route'),
    navigation.currentEntry.getState()?.router?.stack.at(-1)[2]]`);
  assert.deepEqual(settled,['/','/','/'],'two native Back clicks keep the view and address together');
  assert.deepEqual(await page.evaluate('matrix.errors'), []);
}

export function awaitedPopTests(test,run,mode,helpers,deadline) {
  for(const change of ['', 'visit', 'scope', 'intervening', 'restore', 'duplicate']){
    test(`history commits adjacent Back ${change||'direct'}/${mode}`,
      ()=>run(({page})=>adjacentBack(page,change),mode,{fixture:'window'}),deadline);
  }
  for(const [change,from,to] of [
    ['', 'at>0&&recentPush?.visit===id', 'false'],
    ['visit', 'recentPush?.visit===id', 'recentPush'],
    ['scope', 'from&&record?.scope===routeScope', 'from'],
    ['restore', 'recentPush=null;', ''],
    ['intervening', 'recentPush=navigationType===', 'if(navigationType)recentPush=navigationType==='],
  ]){
    test(`history commits adjacent Back seed ${change||'lookup'}/${mode}`,async()=>{
      const seed=html=>once(html,from,to);
      const why=change==='visit'||change==='scope'?'a foreign record cannot select a traversal':
        'an adjacent Back uses the last verified push';
      await assert.rejects(()=>run(({page})=>adjacentBack(page,change),mode,{fixture:'window',seed}),
        error=>error.code==='ERR_ASSERTION'&&error.message.startsWith(why));
    },deadline);
  }
  test(`history commits focus reuse/${mode}`,()=>run(({page})=>focusHistoryWork(page,mode),mode,{fixture:'window'}),deadline);
  for(const [field,from,to] of [
    ['write','if(fields.focus&&old.router','if(false&&fields.focus&&old.router'],
    ['key','fields.focus.every((key,i)=>key===old.focus[i])','true'],
    ['visit','old.focusVisit===fields.focusVisit','true'],
    ['frame','old.focusFrame===fields.focusFrame','true'],
    ['cleanup',"!('kept' in old||'visitState' in old)",'true'],
  ]){
    test(`history commits focus reuse seed ${field}/${mode}`,async()=>{
      const seed=html=>once(html,from,to);
      const why=field==='write'?'repeat focus stamps only the destination':'a changed departure must be recorded';
      await assert.rejects(()=>run(({page})=>focusHistoryWork(page,mode),mode,{fixture:'window',seed}),
        error=>error.code==='ERR_ASSERTION'&&error.message.startsWith(why));
    },deadline);
  }
  test(`history commits two native Back clicks/${mode}`,
    ()=>run(({page})=>nativeDoubleBack(page,helpers),mode),deadline);
  for (const [fixture,size,scroll] of [['ready',24,true],['many',192,true],['window',24,false],['window-many',192,false]]) {
    test(`history commits entry record ${fixture}/${mode}`,
      ()=>run(({page})=>entryRecordWork(page,size,scroll,mode),mode,{fixture}),deadline);
  }
  for (const [fixture,size] of [['ready-sensitive',24],['many-sensitive',192]]) {
    test(`history commits sensitive entry record ${fixture}/${mode}`,
      ()=>run(({page})=>entryRecordWork(page,size,true,mode),mode,{fixture}),deadline);
  }
  test(`history commits sensitive entry record decode seed/${mode}`, async()=>{
    const anchor="if(navigationType!=='traverse'){";
    const seed=html=>once(html,anchor,"if(navigationType==='push')current();"+anchor);
    await assert.rejects(()=>run(({page})=>entryRecordWork(page,24,true,mode),mode,{fixture:'ready-sensitive',seed}),
      error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='push decodes at most one record per entry');
  },deadline);
  for (const [fixture,scroll,anchor,replacement,assertion] of [
    ['ready',true,'if(fields)writeRecord(fields);',
      'if(fields?.scroll&&fields.focus){const {scroll,...focus}=fields;writeRecord({scroll});writeRecord(focus);}else if(fields)writeRecord(fields);',
      'departure records focus and scroll together before stamping the new entry'],
    ['ready',true,'focus,focusVisit:', 'focus:[],focusVisit:',
      'departure records focus and scroll together before stamping the new entry'],
    ['window',false,'current=()=>record??=readRecord()',
      'current=()=>readRecord()',
      'Back shares its decoded entry records'],
  ]) {
    test(`history commits entry record seed ${fixture}/${mode}`,async()=>{
      const seed = html => once(html,anchor,replacement);
      await assert.rejects(()=>run(({page})=>entryRecordWork(page,24,scroll,mode),mode,{fixture,seed}),
        error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]===assertion);
    },deadline);
  }
  for (const kind of ['host','missed','dropped','replace-throws','traverse-throws','reverse','native-refusal','link','person-hit','refusal-restore']) {
    test(`history commits adverse receipt ${kind}/${mode}`,()=>run(({page})=>adverseReceipt(page,kind,helpers),mode),deadline);
  }
  for (const kind of ['two','turn','alternate','replace','other','link','person','native']) {
    test(`history commits awaited pop ${kind}/${mode}`,()=>run(({page})=>awaitedPop(page,kind,helpers),mode),deadline);
  }
  for (const kind of ['alternate','replace']) {
    test(`history commits settled receipt presentation ${kind}/${mode}`,
      ()=>run(({page,frame})=>receiptPresentation(page,kind,{frame},mode),mode),deadline);
    test(`history commits settled receipt restoration seed ${kind}/${mode}`,async()=>{
      const seed = html => once(html,/(if\((?:url&&!active|!active&&url)\)\{[\s\S]*?stamp\(url,[^;]+;)/,
        '$1routeRestore();');
      await assert.rejects(()=>run(({page,frame})=>receiptPresentation(page,kind,{frame},mode),mode,{seed}),
        error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]===
          'a superseded receipt keeps focus and manual scroll');
    },deadline);
  }
  for (const kind of ['third','replace']) {
    test(`history commits settled receipt scalar ${kind}/${mode}`,
      ()=>run(({page,frame})=>receiptScalar(page,kind,{frame}),mode,{fixture:'scalar-pop'}),deadline);
  }
  if (mode === 'dev') {
    for (const size of [8,64]) for (const [fixture,first,second,back,push] of [
      ['ready','push','alternate','back','alternate'], ['window','push','alternate','back','alternate'],
      ['scalar-pop','next','third','to-b','third'],
    ]) for (const move of [push,'replace']) {
      test(`history commits superseded receipt work ${fixture}/${size}/${move}`,
        ()=>run(({page})=>receiptWork(page,size,first,second,back,move),mode,{fixture}),deadline);
    }
    test('history commits superseded receipt work refuses a history scan',async()=>{
      const seed = html => once(html,/if\((?:url&&!active|!active&&url)\)\{/,
        '$&navigation.entries()[0].getState();');
      await assert.rejects(()=>run(({page})=>receiptWork(page,64,'push','alternate','back','alternate'),mode,{seed}),
        error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='superseded receipt reads no retained history');
    },deadline);
  }
  test(`history commits stale request rejection/${mode}`,
    ()=>run(({page})=>lateRejection(page),mode),deadline);
  test(`history commits stale request rejection seed/${mode}`,async()=>{
    const seed=html=>once(html,'if(pending===request)pending=null;','pending=null;');
    await assert.rejects(()=>run(({page})=>lateRejection(page),mode,{seed}),
      error=>error.code==='ERR_ASSERTION'&&error.message.startsWith('an old rejection leaves the newer request to the same key pending'));
  },deadline);
  test(`history commits two Back expressions/${mode}`,
    ()=>run(({page})=>doubleBack(page),mode,{fixture:'ready-double'}),deadline);
  test(`history commits supersession seed/${mode}`,async()=>{
    const seed = html => once(html,'if(request){','if(request&&active){');
    await assert.rejects(()=>run(({page})=>awaitedPop(page,'alternate',helpers),mode,{seed}),
      error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='a late receipt does not undo the accepted route');
  },deadline);
  for (const [kind, anchor, change, assertion] of [
    ['host','record=null;if(navigationType', 'if(navigationType)record=null;if(navigationType',
      'host record changes invalidate the stamp'],
    ['link', 'function stamp(url,push){', "function stamp(url,push){if(traversing==='link')return;",
      'routed link ends the outstanding request'],
  ]) {
    test(`history commits adverse receipt seed ${kind}/${mode}`,async()=>{
      const seed = html => once(html,anchor,change);
      await assert.rejects(()=>run(({page})=>adverseReceipt(page,kind,helpers),mode,{seed}),
        error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]===assertion);
    },deadline);
  }
  test(`history commits awaited pop seed extra requests/${mode}`,async()=>{
    const seed = html => once(html,'if(!pending)routePop(target);',
      'if(target)routePop(pending?navigation.entries()[historyEntry().index-1]:target);');
    await assert.rejects(()=>run(({page})=>popHistoryWork(page,16,mode),mode,{seed}),
      error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='a burst submits one initial traversal');
  },deadline);
  test(`history commits superseded scalar draft/${mode}`,
    ()=>run(({page})=>supersededDraft(page),mode,{fixture:'scalar-pop'}),deadline);
  test(`history commits superseded scalar draft seed/${mode}`,async()=>{
    const seed = html => once(html,/routeRestore\(\);\s*\}\);/, 'turn(()=>write(0,0));routeRestore();});');
    await assert.rejects(()=>run(({page})=>supersededDraft(page),mode,{fixture:'scalar-pop',seed}),
      error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='the root edit survives a superseded traversal');
  },deadline);
  const compound = html => once(html,'function turn(body){',
    'function turn(body){if(matrix.changeArray){matrix.changeArray=false;read().find(Array.isArray)[0]=7;}');
  test(`history commits compound stamp/${mode}`,
    ()=>run(({page})=>compoundStamp(page),mode,{fixture:'scalar-object',seed:compound}),deadline);
  test(`history commits compound stamp seed/${mode}`,async()=>{
    const seed = html => once(compound(html),'adopt(r,view());',
      "if(performance.getEntriesByType('navigation')[0].type==='reload')read().find(Array.isArray)[0]=7;adopt(r,view());");
    await assert.rejects(()=>run(({page})=>compoundStamp(page),mode,{fixture:'scalar-object',seed}),
      error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='reload initializes the compound root slot');
  },deadline);
  for (const [fixture,size] of [['ready',24],['many',192],['window',24],['window-many',192]]) {
    test(`history commits draft writes ${fixture}/${mode}`,()=>run(({page})=>draftHistoryWork(page,size,mode),mode,{fixture}),deadline);
  }
  for (const [fixture,size] of [['scalar-password',8],['scalar-password-many',64]]) {
    test(`history commits draft writes ${fixture}/${mode}`,()=>run(({page})=>keptHistoryWork(page,size,mode),mode,{fixture}),deadline);
  }
  test(`history commits draft writes seed/${mode}`,async()=>{
    const seed = html => once(html,'if(!url&&published&&record?.router===nav)return;','');
    await assert.rejects(()=>run(({page})=>draftHistoryWork(page,24,mode),mode,{seed}),
      error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]==='unrelated draft turn writes no history');
  },deadline);
  test(`history commits authored Back decode seed/${mode}`,async()=>{
    const seed = html => once(html,'record?.router===nav','current().router===nav');
    await assert.rejects(()=>run(({page})=>popHistoryWork(page,1,mode),mode,{fixture:'ready',seed}),
      error=>error.code==='ERR_ASSERTION'&&error.message.startsWith('the final authored Back receipt'));
  },deadline);
  for (const fixture of ['ready','window']) for (const size of [1,2,16]) {
    test(`history commits awaited pop law ${fixture}/${size}/${mode}`,
      ()=>run(({page})=>popHistoryWork(page,size,mode),mode,{fixture}),deadline);
  }
}
