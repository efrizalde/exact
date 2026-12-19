import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {seedPublication, withoutDevelopmentHost} from './declared-split-bytes.mjs';

const pane = (page,id='scroll') => page.evaluate(`[matrix.node('${id}').scrollLeft,matrix.node('${id}').scrollTop]`);
const setPane = (page,id,x,y) => page.evaluate(`matrix.node('${id}').scrollTo(${x},${y})`);

export function mountedCases(test, run, record, deadline) {
  for (const mode of ['dev','release']) {
    for (const [target, fixtures] of [['pane',['ready','many']],['window',['window','window-many']]]) {
      for (const fixture of fixtures) {
        const site = target==='pane'?`mounted-${fixture}`:fixture;
        record('mounted-visit',mode,{fixture:site,target,countWindow:true},`mounted-visit/${mode}/${target}/${fixture}`);
      }
    }
    for (const [leg,fixture] of [
      ['recreated','recreated'], ['link','linked'], ['reselect-abort','ready'],
      ['shared-pane','shared-pane'], ['cross-route-fragment','fragment-tabs'],
      ['unreachable-window-pane-back','short-document'], ['rapid-window-selection','window'],
      ['stack-only-publication','stack-pane'], ['document-tab-position','window'],
      ['recreated-owned-pane','covered-changes'], ['covered-pop','covered-changes'],
      ['parameter-change','covered-changes'],
      ...(mode==='release'?[['split-authored-boundary','split-marker']]:[]),
    ]) {
      record('mounted-fallback',mode,{fixture,leg,countWindow:true},`mounted-fallback/${mode}/${leg}`);
    }
    for (const [seed,assertion] of [
      ['reset-pane','the reactivated visit keeps its offset'],
      ['extra-pane-write','reactivation writes no retained element offsets'],
      ...(mode==='dev'?[['retained-row-scan','reset visits no retained rows']]:[]),
    ]) test(`history commits mounted seed ${seed}/${mode}`,async()=>{
      await assert.rejects(()=>run('mounted-visit',mode,{fixture:'mounted-many',target:'pane',seed,countWindow:true}),
        error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]===assertion);
      console.info('HISTORY_SEED',JSON.stringify({seed,mode,assertion}));
    },deadline);
  }
}

export function countResetRows(matrix, seed, development) {
  if (development) {
    const {get} = Object.getOwnPropertyDescriptor(HTMLElement.prototype,'dataset');
    Object.defineProperty(HTMLElement.prototype,'dataset',{configurable:true,get(){
      if ((matrix.inReset||matrix.countIncoming&&matrix.reactivating)
          && this.getAttribute('data-testid')==='retained') matrix.resetRows++;
      return get.call(this);
    }});
    const query = Element.prototype.querySelectorAll;
    Element.prototype.querySelectorAll = function (selector) {
      const nodes = query.call(this, selector);
      if (matrix.inReset) {
        for (const node of nodes) {
          if (node.getAttribute('data-testid') === 'scroll') matrix.resetPanes++;
        }
      }
      return nodes;
    };
  }
  matrix.resetRows = 0;
  matrix.resetPanes = 0;
  navigation.addEventListener('currententrychange',event=>{
    if (matrix.reactivating&&seed==='retained-row-scan'&&event.navigationType==='push') {
      for (const node of document.querySelectorAll('[data-testid=retained]')) void node.dataset.k;
    }
  });
  const raf = window.requestAnimationFrame;
  window.requestAnimationFrame = function(callback) {
    if (!String(callback).includes('routeScrollEpoch')) return raf.call(this,callback);
    return raf.call(this,time=>{
      matrix.inReset = matrix.reactivating;
      try {
        callback(time);
        if (matrix.inReset && (seed==='reset-pane'||seed==='extra-pane-write')) {
          const node=matrix.node('scroll');
          node.scrollTop=seed==='reset-pane'?0:node.scrollTop;
        }
      } finally {
        matrix.inReset = false;
      }
    });
  };
}

function stackDigest(site, mode, inputs, {seed, provenance = text => text} = {}) {
  const digest = createHash('sha256');
  for (const path of readdirSync(site,{recursive:true}).sort()) {
    if (statSync(join(site,path)).isFile()) {
      let bytes = readFileSync(join(site,path));
      if (path.endsWith('.html') && path !== '404.html') {
        if (seed && path === 'index.html') bytes = seedPublication(bytes.toString(),seed);
        if (mode === 'dev') bytes = withoutDevelopmentHost(bytes.toString());
      }
      if (path === 'provenance.json' && mode === 'dev') {
        const text = provenance(bytes.toString());
        assert.equal(JSON.parse(text).inputs_sha256,inputs,'stack provenance matches the compiled inputs');
        bytes = text.replace(inputs,'');
      }
      digest.update(path+'\0').update(bytes);
    }
  }
  return digest.digest('hex');
}

export function assertStackPublication(site, mode) {
  // Check the plan-dependent fingerprint separately and pin every other provenance byte.
  const inputs = mode === 'dev' ? readFileSync(site+'.sha256','utf8') : null;
  if (mode === 'dev') assert.match(inputs,/^[a-f0-9]{64}$/);
  const expected = {
    dev: '9670b036c1ef688e0791b892d1b4efd8cc912595b3eef8796b27663412a46f9f',
    release: 'a10aaed6b59dd07e919014a467b2a8295642a21fbd163cddc1921f0311729ed6',
  };
  const message = 'stack-only publication matches its recorded artifacts';
  const check = seed => assert.equal(stackDigest(site,mode,inputs,{seed}),expected[mode],message);
  check();
  assert.throws(()=>check('route'),error=>error.code==='ERR_ASSERTION' && error.message.startsWith(message));
  const extra = mkdtempSync(join(tmpdir(),'exact-stack-'));
  try {
    const empty = stackDigest(extra,mode,inputs);
    writeFileSync(join(extra,'style.css'),'body {}');
    assert.notEqual(stackDigest(extra,mode,inputs),empty,'the pin includes additional assets');
  } finally {
    rmSync(extra,{recursive:true,force:true});
  }
  if (mode === 'dev') {
    check('host');
    const changed = (inputs[0] === '0' ? '1' : '0') + inputs.slice(1);
    assert.throws(()=>stackDigest(site,mode,changed),
      error=>error.code==='ERR_ASSERTION' && error.message.startsWith('stack provenance matches the compiled inputs'));
    assert.equal(stackDigest(site,mode,changed,{provenance:text=>text.replace(inputs,changed)}),
      expected.dev,'an updated input fingerprint leaves the publication pin intact');
    assert.notEqual(stackDigest(site,mode,inputs,{provenance:text=>text+'\n'}),
      expected.dev,'the pin includes provenance whitespace');
  }
}

export async function retainedScrollAndFocus(page, {clickAndFrame}) {
  await page.evaluate("matrix.kept = matrix.node('scroll'); matrix.kept.scrollTo(80,650)");
  assert.equal(await page.evaluate('matrix.kept.scrollTop'),650,'the list reaches its saved offset');
  await clickAndFrame(page, 'other');
  await page.evaluate(`const heading=matrix.node('heading');
    heading.tabIndex=-1;heading.focus({preventScroll:true});
    matrix.elementWrites=[];matrix.focusedNodes=[];
    document.addEventListener('focusin',event=>matrix.focusedNodes.push(event.target.dataset.testid));`);
  await clickAndFrame(page, 'list');
  assert.deepEqual(await page.evaluate(`[location.pathname, matrix.kept===matrix.node('scroll'),
    matrix.kept.scrollLeft, matrix.kept.scrollTop, matrix.elementWrites.length]`),
    ['/',true,80,650,0],'reselect keeps the same list at its offset with zero element writes');
  assert.deepEqual(await page.evaluate('[document.activeElement.tagName,matrix.focusedNodes]'),
    ['BODY',[]],'reselect leaves focus with the browser');

  await page.evaluate(`document.head.appendChild(document.createElement('style')).textContent=
    'header [data-testid=heading]{margin-top:1200px!important}'`);
  await clickAndFrame(page, 'alternate');
  assert.deepEqual(await page.evaluate(`[location.pathname,document.activeElement===matrix.node('heading'),
    matrix.kept.isConnected,matrix.kept.scrollLeft,matrix.kept.scrollTop]`),
    ['/alternate',true,true,80,650],'the push focuses its heading and keeps the covered list offset');
  assert.equal(await page.evaluate('scrollY'),0,'landing focus does not scroll to the offscreen heading');
  assert.equal(await page.evaluate("matrix.node('heading').getBoundingClientRect().top>innerHeight"),
    true,'the landing target is below the viewport');
  assert.deepEqual(await page.evaluate('matrix.errors'),[],'the combined journey reports no browser errors');
}

export async function mountedVisit(page, {target, fixture, mode, seed}, {toolbar,clickAndFrame}) {
  const scroller = target === 'pane';
  const position = () => page.evaluate(scroller ? "[matrix.node('scroll').scrollLeft,matrix.node('scroll').scrollTop]" : '[scrollX,scrollY]');
  const move = pair => page.evaluate(`scrollTo(${pair});${scroller ? `matrix.node('scroll').scrollTo(${pair})` : ''}`);
  const home = [80,650], other = [52,280];
  await move(home);
  assert.deepEqual(await position(),home,'the fixture reaches the first tab offset');
  if (scroller) await page.evaluate("matrix.retainedPane=matrix.node('scroll')");
  await clickAndFrame(page, 'other');
  assert.deepEqual(await position(),[0,0],'a first visit to a tab starts at top');
  if (scroller) {
    assert.deepEqual(await page.evaluate('[matrix.retainedPane.isConnected,matrix.retainedPane.scrollLeft,matrix.retainedPane.scrollTop]'),
      [true,...home],'the covered pane stays mounted at its offset');
  }
  await move(other);
  assert.deepEqual(await position(),other,'the fixture reaches the second tab offset');
  await page.evaluate(`matrix.windowWrites=0;matrix.elementWrites=[];matrix.resetRows=0;matrix.resetPanes=0;
    matrix.countIncoming=${scroller};matrix.reactivating=true`);
  const start = performance.now();
  await clickAndFrame(page, 'list');
  await page.evaluate('matrix.reactivating=false');
  assert.equal(await page.evaluate('location.pathname'),'/','the new entry activates the first tab');
  if (scroller) assert.equal(await page.evaluate("matrix.retainedPane===matrix.node('scroll')"),true,'the same pane is active');
  const writes = await page.evaluate('({window:matrix.windowWrites,elements:matrix.elementWrites.length})');
  const actual = await position();
  const rows = await page.evaluate("document.querySelectorAll('[data-testid=retained]').length");
  const resetRows = mode==='dev' ? await page.evaluate('matrix.resetRows') : undefined;
  const resetPanes = mode==='dev' ? await page.evaluate('matrix.resetPanes') : undefined;
  assert.equal(rows,fixture.endsWith('many')?192:24,'the fixture mounts every counted row');
  console.info('HISTORY_MOUNTED_VISIT',JSON.stringify({mode,target,rows,actual,writes,resetRows,resetPanes,ms:performance.now()-start,seed}));
  assert.deepEqual(actual,scroller?home:[0,0],scroller?'the reactivated visit keeps its offset':'document positioning follows the ordinary tab reset');
  assert.equal(writes.elements,0,'reactivation writes no retained element offsets');
  assert.equal(writes.window,1,'reactivation writes the shared window once');
  if(mode==='dev'){
    assert.equal(resetRows,0,'reset visits no retained rows');
    assert.equal(resetPanes,scroller?1:0,'reset considers only the shown pane');
  }
  await toolbar(page,-1);
  assert.deepEqual([await page.evaluate('location.pathname'),await position()],['/other',other],'Back restores the other tab entry');
  await toolbar(page,1);
  assert.deepEqual([await page.evaluate('location.pathname'),await position()],['/',scroller?home:[0,0]],'Forward restores the first tab entry');
  await clickAndFrame(page, 'list');
  assert.deepEqual(await position(),scroller?home:[0,0],'selecting the same root follows the ordinary route path');
  assert.deepEqual(await page.evaluate('matrix.errors'),[],'tab selection reports no browser errors');
}

export async function mountedFallback(page, leg, {frame,toolbar,click,clickAndFrame,wait}) {
  const set = (x,y) => page.evaluate(`matrix.node('scroll').scrollTo(${x},${y});scrollTo(${x},${y})`);
  const position = () => page.evaluate("[scrollX,scrollY,matrix.node('scroll').scrollLeft,matrix.node('scroll').scrollTop]");
  const home = [80,650,80,650];
  if (leg==='link') {
    const marker = await page.evaluate(`fetch('/').then(r=>r.text()).then(html=>
      new DOMParser().parseFromString(html,'text/html').querySelector('[data-testid=scroll-hook-marker]').textContent)`);
    assert.equal(marker,'for(const node of routeScrollers()){','the cold page includes the authored reset text');
    assert.equal(await page.evaluate("matrix.text('scroll-hook-marker')"),marker,'activation preserves the authored reset text');
  }
  await set(80,650);
  assert.deepEqual(await position(),home,'the setup reaches both offsets');
  if (leg==='reselect-abort') {
    const root = await page.evaluate('navigation.currentEntry.index');
    await clickAndFrame(page, 'push');
    await page.evaluate('matrix.holdBack()');
    await click(page,'list');
    assert.equal(await wait(page,'matrix.held?.started'),true,'the real traversal waits for confirmation');
    const saved = `navigation.entries()[${root}].getState().scroll`;
    const before = await page.evaluate(saved);
    await page.evaluate("matrix.held.release('reselect refused')");
    assert.equal(await wait(page,"matrix.rejections.some(([phase,message])=>phase==='committed'&&message==='reselect refused')"),true,
      'the real traversal aborts its reselect');
    assert.equal(await page.evaluate('location.pathname'),'/','the refused traversal rewrites the current entry to the accepted reselect');
    assert.deepEqual(await page.evaluate(saved),before,'the aborted reselect leaves the root scroll record intact');
    await toolbar(page,-1);
    assert.deepEqual(await position(),home,'ordinary Back after the abort restores the root without a stale reset');
    await clickAndFrame(page, 'push');
    await click(page,'list');
    assert.equal(await wait(page,"location.pathname==='/'"),true,'the accepted reselect returns to the root');
    await frame(page);
    assert.deepEqual(await position(),home,'the accepted pop restores its browser entry');
    await clickAndFrame(page, 'push');
    await set(80,650);
    await clickAndFrame(page, 'replace');
    assert.equal(await page.evaluate('location.pathname'),'/alternate','the replacement is accepted');
    assert.deepEqual(await position(),[0,0,0,0],'a replacement starts at top');
    await set(80,650);
    await page.evaluate("matrix.breakHistory='pushState';matrix.windowWrites=0;matrix.elementWrites=[]");
    await clickAndFrame(page, 'other');
    assert.deepEqual(await page.evaluate('[location.pathname,scrollX,scrollY,matrix.windowWrites,matrix.elementWrites.length]'),
      ['/alternate',80,650,0,0],'a refused entry publishes no scroll placement');
  } else {
    await page.evaluate("matrix.originalPane=matrix.node('scroll');matrix.originalDocument=matrix.token");
    await clickAndFrame(page, 'other');
    assert.deepEqual(await position(),[0,0,0,0],'the first tab selection begins at top');
    await set(52,280);
    await click(page,leg==='link'?'home-link':'list');
    assert.equal(await wait(page,"location.pathname==='/'"),true,'the home entry becomes active');
    await frame(page);
    const rebuilt = leg==='recreated';
    assert.deepEqual(await page.evaluate("[matrix.originalPane.isConnected,matrix.originalPane===matrix.node('scroll'),matrix.originalDocument===matrix.token]"),
      [!rebuilt,!rebuilt,true],'the fixture verifies its actual mount and document identities');
    assert.deepEqual(await position(),rebuilt?[0,0,0,0]:[0,0,80,650],
      rebuilt?'the recreated pane starts at top':'a same-document link preserves the retained pane');
  }
  assert.deepEqual(await page.evaluate('matrix.errors'),[],'the settled selection reports no browser errors');
}

export async function mountedFinding(page, leg, {frame,toolbar,click,clickAndFrame,wait}) {
  switch (leg) {
    case 'shared-pane':
      await page.evaluate("matrix.shared=matrix.node('scroll')");
      await clickAndFrame(page, 'other');
      await setPane(page,'scroll',0,400);
      assert.deepEqual(await pane(page),[0,400],'the shared pane reaches the outgoing offset');
      await clickAndFrame(page, 'list');
      assert.equal(await page.evaluate("matrix.shared===matrix.node('scroll')"),true,'both tabs use the same pane');
      assert.deepEqual(await pane(page),[0,0],'a shared pane resets for the incoming tab');
      break;
    case 'cross-route-fragment': {
      const token = await page.evaluate('matrix.token');
      await click(page,'cross-fragment');
      assert.equal(await wait(page,"location.pathname==='/other'&&location.hash==='#other-details'"),true,'the cross-route fragment is current');
      await frame(page);
      assert.deepEqual(await page.evaluate('[matrix.token,matrix.calls,matrix.options]'),[token,[],[['push',false]]],
        'one intercepted link keeps the document and needs no URL rewrite');
      assert.equal(await page.evaluate(`[...document.querySelectorAll('[id=other-details]')].some(node=>{
        const box=node.getBoundingClientRect();return !node.closest('[inert]')&&box.top>=0&&box.top<innerHeight
      })`),true,'the browser brings the cross-route fragment into view');
      break;
    }
    case 'unreachable-window-pane-back': {
      await page.evaluate("matrix.extent=matrix.node('document-extent');scrollTo(0,900)");
      assert.equal(await page.evaluate('scrollY'),900,'the outgoing document reaches 900');
      await clickAndFrame(page, 'other');
      await page.evaluate(`const style=document.head.appendChild(document.createElement('style'));
        style.textContent='[data-testid=document-extent]{display:none!important}'`);
      await clickAndFrame(page, 'list');
      assert.ok(await page.evaluate('document.documentElement.scrollHeight-innerHeight<900'),'the old window offset is unreachable');
      await page.evaluate("matrix.node('scroll').tabIndex=-1;matrix.node('scroll').focus({preventScroll:true})");
      for (const type of ['keyDown','keyUp']) {
        await page.call('Input.dispatchKeyEvent',{type,key:'End',code:'End',windowsVirtualKeyCode:35});
      }
      assert.equal(await wait(page,`(()=>{const n=matrix.node('scroll');
        return n.scrollTop===n.scrollHeight-n.clientHeight&&n.scrollTop>400})()`),true,'keyboard scroll moves the active pane');
      const saved = await pane(page);
      await clickAndFrame(page, 'other');
      await toolbar(page,-1);
      assert.deepEqual(await pane(page),saved,'an unreachable window offset leaves the pane departure checkpoint intact');
      break;
    }
    case 'rapid-window-selection':
      await page.evaluate(`scrollTo(0,600);matrix.rapidStart=scrollY;
        matrix.node('other').click();matrix.node('list').click()`);
      assert.equal(await page.evaluate('matrix.rapidStart'),600,'the first tab reaches 600 before the two selections');
      await frame(page);
      await clickAndFrame(page, 'other');
      assert.equal(await page.evaluate('scrollY'),0,'a same-task pair of selections leaves the other window at top');
      break;
    case 'stack-only-publication':
      await setPane(page,'scroll',0,400);
      assert.deepEqual(await pane(page),[0,400],'the stack pane reaches the outgoing offset');
      await clickAndFrame(page, 'next');
      assert.equal(await page.evaluate("matrix.text('route')"),'/items/b','the stack pushes a detail');
      await toolbar(page,-1);
      assert.deepEqual(await pane(page),[0,400],'browser Back restores the stack pane');
      break;
    case 'document-tab-position':
      await page.evaluate('scrollTo(0,600)');
      assert.equal(await page.evaluate('scrollY'),600,'the tab reaches its document offset');
      await clickAndFrame(page, 'other');
      await clickAndFrame(page, 'list');
      assert.equal(await page.evaluate('scrollY'),0,'a reselected document tab starts at the origin');
      break;
    case 'recreated-owned-pane':
      await page.evaluate("matrix.original=matrix.node('scroll')");
      await clickAndFrame(page, 'other');
      await click(page,'toggle-pane');
      await clickAndFrame(page, 'list');
      assert.equal(await page.evaluate('matrix.original.isConnected'),false,'the first return removes the hidden pane');
      await clickAndFrame(page, 'other');
      await click(page,'toggle-pane');
      await page.evaluate(`navigation.addEventListener('currententrychange',function mount(event){
        if(event.navigationType!=='push'||location.pathname!=='/')return;
        navigation.removeEventListener('currententrychange',mount);
        matrix.recreated=matrix.node('scroll');
        matrix.recreated.scrollTop=250;
        matrix.mountedOffset=matrix.recreated.scrollTop;
      })`);
      await clickAndFrame(page, 'list');
      assert.equal(await page.evaluate('matrix.mountedOffset'),250,'the replacement pane reaches a nonzero offset before reset');
      assert.equal(await page.evaluate("matrix.recreated===matrix.node('scroll')&&matrix.recreated!==matrix.original"),true,'the same visit mounts a different pane');
      assert.deepEqual(await pane(page),[0,0],'a pane mounted on return gets the zero write');
      break;
    case 'covered-pop':
    case 'parameter-change': {
      const pop = leg==='covered-pop';
      if (pop) await page.evaluate("matrix.previousPane=matrix.node('scroll')");
      await clickAndFrame(page, 'push');
      assert.equal(await page.evaluate('location.pathname'),'/detail/a','a detail visit is active before cover');
      if (!pop) await page.evaluate("matrix.previousPane=matrix.node('scroll')");
      await clickAndFrame(page, 'other');
      await page.evaluate("matrix.previousPane.scrollTop=250;matrix.elementWrites=[]");
      assert.equal(await page.evaluate('matrix.previousPane.scrollTop'),250,'the covered pane can reach a nonzero offset');
      await clickAndFrame(page, pop?'pop-covered':'replace-covered');
      assert.equal(await page.evaluate('location.pathname'),pop?'/':'/detail/b','the destination selects the changed stack');
      assert.deepEqual(await pane(page),[0,0],'a changed covered visit gets the zero write');
      assert.ok(await page.evaluate("matrix.elementWrites.some(([id,point])=>id==='scroll'&&point[0]===0&&point[1]===0)"),'the writer resets the changed pane');
      break;
    }
    case 'split-authored-boundary':
      assert.equal(await page.evaluate("matrix.text('edited')"),'const view=','the cold document carries the authored marker');
      await click(page,'other');
      assert.equal(await wait(page,"matrix.text('route')==='Other'"),true,'the split region mounts with the authored boundary text');
      break;
    default:
      throw Error('Unknown retained selection case '+leg);
  }
}

export const recoveryNames = [
  'shorter-pane', 'rows-four-seconds-late', 'move-then-depart', 'freeze-with-queued-frame',
  'recreated-pane', 'native-fragment', 'layout-clamp',
];

export async function scrollRecovery(open, name, {frame, wait, toolbar, click}) {
  return open(async (page,origin) => {
    // The older route is recreated on Back. Both panes initially reach their own samples.
    await click(page,'other');
    assert.equal(await wait(page,"matrix.text('route')==='/other'"),true,'first routed link publishes');
    await frame(page);
    await setPane(page,'scroll',500,500);
    await setPane(page,'scroll-2',70,675);
    assert.deepEqual(await pane(page),[500,500],'the first pane reaches both saved axes');
    assert.deepEqual(await pane(page,'scroll-2'),[70,675],'the second pane reaches its distinct saved pair');

    if (name === 'native-fragment') {
      await click(page,'fragment');
      assert.equal(await wait(page,"location.hash==='#anchor'"),true,'the browser follows the native fragment');
      await setPane(page,'scroll',85,410);
    }
    await click(page,'detail');
    assert.equal(await wait(page,"matrix.text('route')==='/detail'"),true,'departure publishes detail');
    assert.equal(await page.evaluate("!!matrix.node('scroll')"),false,'departure unmounts the pane');
    if (!['recreated-pane','native-fragment'].includes(name)) await click(page,'rows');
    if (name === 'shorter-pane') {
      await page.evaluate(`matrix.short=document.head.appendChild(document.createElement('style'));
        matrix.short.textContent='[data-testid^=scroll]{scrollbar-width:none}[data-testid^=scroll]>:first-child{width:390px!important;min-width:390px!important}';`);
    }
    if (name === 'recreated-pane') {
      await page.evaluate(`matrix.short=document.head.appendChild(document.createElement('style'));
        matrix.short.textContent='[data-testid=scroll-2]{scrollbar-width:none}[data-testid=scroll-2] [data-testid=pane-extent]{height:450px!important;min-height:450px!important}';`);
    }
    await toolbar(page,-1);
    await frame(page);
    assert.equal(await page.evaluate("matrix.text('route')"),'/other','Back mounts the saved route');

    let expected;
    switch (name) {
      case 'shorter-pane':
        assert.deepEqual(await page.evaluate(`(() => {
          const n=matrix.node('scroll');return [n.scrollWidth-n.clientWidth,n.scrollHeight-n.clientHeight];
        })()`),[70,300],'the new layout has shorter bounds on both axes');
        expected = [70,300];
        break;
      case 'rows-four-seconds-late':
        assert.deepEqual(await pane(page),[0,300],'short rows clamp the first attempt');
        await Bun.sleep(4_100);
        await click(page,'rows');
        expected = [500,500];
        break;
      case 'move-then-depart': {
        const point = await page.evaluate(`(() => {
          const b=matrix.node('scroll').getBoundingClientRect();return {x:b.x+20,y:b.y+20};
        })()`);
        await page.call('Input.dispatchMouseEvent',{type:'mouseWheel',...point,deltaX:0,deltaY:-180});
        assert.equal(await wait(page,"matrix.node('scroll').scrollTop===120"),true,'the wheel moves A while B is waiting');
        assert.deepEqual(await pane(page,'scroll-2'),[0,300],'B still lacks its saved extent');
        await click(page,'detail');
        assert.equal(await wait(page,"matrix.text('route')==='/detail'"),true,'the second departure publishes detail');
        await click(page,'rows');
        await toolbar(page,-1);
        expected = [0,120];
        break;
      }
      case 'freeze-with-queued-frame': {
        const token = await page.evaluate('matrix.token');
        await page.evaluate(`(() => {
          const raf=window.requestAnimationFrame;
          window.requestAnimationFrame=function(callback) {
            if (!matrix.queuedRestore&&(/routeScrollEpoch/.test(callback)||callback.name==='routeScrollAttempt')) {
              matrix.queuedRestore=callback;
              return 0;
            }
            return raf.call(window,callback);
          };
        })()`);
        await click(page,'rows');
        assert.equal(await wait(page,'!!matrix.queuedRestore'),true,'ready content queues a restore before freeze');
        assert.notDeepEqual(await pane(page),[500,500],'the queued attempt has not run');
        await page.navigate(origin+'/__outside');
        await toolbar(page,-1);
        assert.equal(await wait(page,`matrix.token===${JSON.stringify(token)}&&matrix.returns.includes(true)`),true,
          'the original document resumes through a persisted pageshow');
        expected = [500,500];
        break;
      }
      case 'recreated-pane':
        assert.deepEqual(await pane(page),[500,500],'A first restores while B remains short');
        assert.deepEqual(await pane(page,'scroll-2'),[70,300],'B cannot reach its saved position yet');
        await page.evaluate("matrix.oldPane=matrix.node('scroll');matrix.oldKey=matrix.oldPane.dataset.k");
        await click(page,'first');
        assert.equal(await page.evaluate('matrix.oldPane.isConnected'),false,'the first pane is removed');
        await click(page,'first');
        assert.equal(await page.evaluate("matrix.node('scroll')!==matrix.oldPane&&matrix.node('scroll').dataset.k===matrix.oldKey"),
          true,'the authored update mounts a different pane at the same key');
        await page.evaluate("matrix.short.remove();matrix.node('scroll-2').firstElementChild.style.height='2401px'");
        expected = [500,500];
        break;
      case 'native-fragment':
        assert.equal(await page.evaluate('location.hash'),'#anchor','Back returns to the fragment entry');
        expected = [85,410];
        break;
      case 'layout-clamp':
        // Give the live pane room to move between the initial clamp and the saved target.
        await page.evaluate(`matrix.node('scroll').addEventListener('scroll',event=>{
          if(event.target.scrollTop===100)matrix.clampedByLayout=true;
        });matrix.node('scroll').firstElementChild.style.cssText='height:250px;min-height:250px'`);
        assert.equal(await wait(page,'!!matrix.clampedByLayout'),true,'layout clamps the live pane before late rows');
        await click(page,'rows');
        expected = [500,500];
        break;
    }
    await frame(page);
    const actual = await pane(page);
    console.info('HISTORY_SCROLL_RECOVERY',JSON.stringify({name,actual,expected}));
    assert.deepEqual(actual,expected,'the saved pane settles after '+name);
    if (name === 'recreated-pane') assert.deepEqual(await pane(page,'scroll-2'),[70,675],'the late second pane also settles');
    if (name === 'move-then-depart') assert.deepEqual(await pane(page,'scroll-2'),[0,300],'the second departure samples B at its live clamp');
    assert.deepEqual(await page.evaluate('matrix.errors'),[],'recovery reports no browser errors');
  },{fixture:'scroll-recovery',cache:name==='freeze-with-queued-frame'});
}
