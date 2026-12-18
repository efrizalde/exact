import assert from 'node:assert/strict';
import {stampTests} from './entry-stamp.mjs';

async function retry(page, {origin, wait}, kind) {
  await page.evaluate("matrix.node('push').click(); matrix.node('alternate').click()");
  const failed = await page.evaluate(`(async()=>{
    const native=navigation.traverseTo;
    let submitted=0;
    navigation.traverseTo=function(key){
      if(++submitted!==1 || ${JSON.stringify(kind)}==='abort' || ${JSON.stringify(kind)}==='hash')
        return native.call(this,key);
      if(${JSON.stringify(kind)}==='throw')throw new DOMException('inactive document','InvalidStateError');
      if(${JSON.stringify(kind)}==='promise')return Promise.resolve();
      if(['push','replace','cache'].includes(${JSON.stringify(kind)}))return {committed:new Promise(()=>{})};
    };
    matrix.submitted=()=>submitted;
    if(${JSON.stringify(kind)}==='abort' || ${JSON.stringify(kind)}==='hash')matrix.holdBack();
    matrix.node('back').click();
    return matrix.text('route');
  })()`);
  assert.equal(failed, '/detail', 'the first Back presents its accepted visit');
  if (kind==='abort'||kind==='hash') {
    assert.equal(await wait(page,'matrix.held?.started'),true,'Chromium reaches the held precommit');
    const beforeAbort = kind==='abort' ? await page.evaluate('matrix.records()') : null;
    await page.evaluate(kind==='abort' ? "matrix.held.release('aborted before commit')" : `
      (()=>{const a=document.createElement('a');a.href='#notes';document.body.append(a);
      a.click();matrix.held.release();})()
    `);
    assert.equal(await wait(page,"matrix.rejections.some(([phase])=>phase==='committed')"),true,
      'Chromium rejects the first commit');
    if (kind==='abort') assert.deepEqual(await page.evaluate('matrix.records()'),beforeAbort,
      'an aborted commit leaves every entry record as it was');
  }
  if (kind==='cache') {
    const token = await page.evaluate('matrix.token');
    await page.navigate(origin+'/__outside');
    await page.traverseDocument(-1);
    assert.equal(await wait(page,`matrix.token===${JSON.stringify(token)}&&matrix.returns.includes(true)`),true,
      'the same document resumes from the browser cache');
  }
  if (kind==='push'||kind==='replace') await page.evaluate(`navigation.navigate('#notes',{history:${JSON.stringify(kind)}}).committed.then(()=>true)`);
  await page.evaluate("matrix.node('back').click()");
  const attempted = await page.evaluate('matrix.submitted()');
  assert.equal(attempted,2,'the next Back submits after the first cannot commit');
  if (kind==='throw'||kind==='replace') return;
  assert.equal(await wait(page,"location.pathname==='/'"),true,'the next Back reaches the root entry');
  assert.deepEqual(await page.evaluate("[matrix.text('route'),navigation.currentEntry.getState().router.stack.at(-1)[2]]"),['/','/']);
}

async function toolbarDuringBacks(page, {wait}) {
  const point = await page.evaluate(`(()=>{
    matrix.node('push').click();matrix.node('alternate').click();
    const info={},native=navigation.traverseTo,hold=Promise.withResolvers();
    matrix.releaseAuthored=hold.resolve;
    matrix.authored=[];
    navigation.addEventListener('currententrychange',event=>{
      if(event.navigationType==='traverse')
        matrix.rejectionBeforeReceipt??=matrix.rejections.some(([phase])=>phase==='committed');
    });
    navigation.traverseTo=function(key){return native.call(this,key,{info});};
    navigation.addEventListener('navigate',event=>{
      if(event.info===info)matrix.intercept.call(event,{precommitHandler(){
        matrix.authored.push(event.signal);
        return hold.promise;
      }});
    });
    const {x,y,width,height}=matrix.node('back').getBoundingClientRect();
    return {x:x+width/2,y:y+height/2};
  })()`);
  const gesture = async () => {
    for (const type of ['mousePressed','mouseReleased'])
      await page.call('Input.dispatchMouseEvent',{type,...point,button:'left',clickCount:1});
  };
  await gesture();
  assert.equal(await wait(page,'matrix.authored.length===1'),true,'the first authored traversal is held before commit');
  await gesture();
  assert.equal(await wait(page,"matrix.text('route')==='/'"),true,'both authored Backs present before the toolbar click');
  const detail = await page.evaluate('navigation.entries()[navigation.currentEntry.index-1].url');
  const history = await page.call('Page.getNavigationHistory');
  const destination = history.entries.find(entry=>entry.url===detail);
  assert.ok(destination, 'the browser can go back one committed entry');
  await page.call('Page.navigateToHistoryEntry',{entryId:destination.id});
  assert.equal(await wait(page,"location.pathname!=='/alternate'"),true,'the browser commits its traversal');
  await page.evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');
  const observed = await page.evaluate(`[location.pathname,matrix.text('route'),
    navigation.currentEntry.getState().router.stack.at(-1)[2]]`);
  const rejection = await page.evaluate('(matrix.releaseAuthored(),[matrix.authored[0].aborted,matrix.rejectionBeforeReceipt])');
  assert.deepEqual(rejection,[true,true],'the browser rejects the authored commit before the toolbar receipt');
  assert.deepEqual(observed,['/detail','/detail','/detail'],'a trusted toolbar Back settles exactly one entry');
}

async function wholeAssignment(page, {wait}) {
  await page.evaluate("matrix.node('push').click()");
  assert.equal(await wait(page,"location.pathname==='/detail'"),true);
  await page.evaluate("matrix.node('back').click()");
  assert.equal(await wait(page,"location.pathname==='/'"),true);
  const read = () => page.evaluate(`[location.pathname,matrix.text('route'),
    navigation.currentEntry.index,navigation.canGoForward]`);
  assert.deepEqual(await read(),['/','/',0,true],'assigning a saved router preserves Forward');
  await page.evaluate('navigation.forward().finished');
  assert.deepEqual(await read(),['/detail','/detail',1,false],'Forward restores the detail');
}

async function compatibleRoute(page, {wait}, missing) {
  const {opened,landed,trigger} = missing==='entry ID'
    ? {opened:'/items/b',landed:'/',trigger:'root'}
    : {opened:'/detail',landed:'/alternate',trigger:'replace'};
  await page.evaluate(missing==='entry ID'
    ? "void Object.defineProperty(NavigationHistoryEntry.prototype,'id',{get:()=>undefined})"
    : "Array.prototype.with=undefined");
  await page.evaluate(`matrix.node(${JSON.stringify(missing==='entry ID'?'next':'push')}).click()`);
  assert.equal(await wait(page,`location.pathname===${JSON.stringify(opened)}`),true);
  await page.evaluate(`matrix.node(${JSON.stringify(trigger)}).click()`);
  assert.equal(await wait(page,`location.pathname===${JSON.stringify(landed)}`),true,
    `route commits without ${missing}`);
  const read = () => page.evaluate(`[location.pathname,matrix.text('route'),
    navigation.currentEntry.index,navigation.canGoForward]`);
  if (missing==='entry ID') {
    assert.deepEqual(await read(),['/','/',0,true],'Back preserves Forward without an entry ID');
    await page.evaluate('navigation.forward().finished');
    assert.deepEqual(await read(),[opened,opened,1,false]);
  } else {
    assert.deepEqual(await read(),[landed,landed,1,false],'Replace writes the top entry');
  }
}

export function requestLifecycleTests(check, mutation) {
  stampTests(check);
  for (const [missing,fixture,anchor,replacement,assertion] of [
    ['entry ID','scalar-pop',"const state=e.index<at&&e.url?.split('#',1)[0]===url&&(e.getState());",
      "const state=e.id!==historyEntry().id&&e.index<at&&e.url?.split('#',1)[0]===url&&(e.getState());",
      'Back preserves Forward without an entry ID'],
    ['Array.with','ready','out.stack=stack.slice();out.stack[last]=','out.stack=stack.with(-1,stack.at(-1));out.stack[last]=',
      'route commits without Array.with'],
  ]) {
    const observe = (page,context)=>compatibleRoute(page,context,missing);
    check('compatible route without '+missing,observe,{fixture});
    check('compatible route seed '+missing,observe,mutation(anchor,replacement,assertion,fixture));
  }
  check('toolbar during authored Backs',toolbarDuringBacks);
  check('toolbar during authored Backs seed',toolbarDuringBacks,mutation(
    'committed.catch(release)','committed.catch(()=>{})','a trusted toolbar Back settles exactly one entry'));
  for (const fixture of ['whole','saved-push','saved-replace']) {
    const whole = fixture==='whole';
    check(whole?'whole router assignment':'saved router move '+fixture,wholeAssignment,{fixture});
    check(whole?'whole router assignment seed':'saved router move seed '+fixture,wholeAssignment,mutation(
      'if(!pending)routePop(target);','if(!pending)stamp(url,false);',
      'assigning a saved router preserves Forward',fixture));
  }
  const cases = [
    ['abort','committed.catch(release)','committed.catch(()=>{})'],
    ['hash'],
    ['throw','}catch{release();}','}catch{}'],
    ['promise',';else release();',';'],
    ['absent',';else release();',';'],
    ['push','if(!publishing&&navigationType)pending=null;', ''],
    ['replace','if(!publishing&&navigationType)pending=null;', ''],
    ['cache','if(persisted){record=null;pending=null;requests.clear();','if(persisted){record=null;'],
  ];
  for (const [kind,anchor,replacement] of cases) {
    const observe = (page,context)=>retry(page,context,kind);
    const cache = kind==='cache';
    check('released request '+kind,observe,{cache});
    if (anchor) check('release request seed '+kind,observe,{
      ...mutation(anchor,replacement,'the next Back submits after the first cannot commit'),cache,
    });
  }
}
