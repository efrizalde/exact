import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {once} from '../support/differential.mjs';

const text = (page, id) => page.evaluate(`matrix.text(${JSON.stringify(id)})`);
const click = (page, id) => page.evaluate(`void matrix.node(${JSON.stringify(id)}).click()`);

async function computedRoute({page, wait}) {
  assert.equal(await text(page, 'computed'), 'detail', 'the computed route is visible before navigation');
  assert.equal(await page.evaluate('location.pathname'), '/', 'computing the route has no navigation effect');
  assert.deepEqual(await page.evaluate('matrix.errors'), [], 'the computed route can run before the first navigation');
  await click(page, 'detail');
  assert.equal(await wait(page, "matrix.text('ordinary')==='declared public'"), true, 'the link reaches the computed route');
  assert.deepEqual(page.errors(), []);
}

async function rootValidation({page, wait}) {
  assert.equal(await text(page, 'divisor'), '1', 'the cold document agrees with activation');
  await click(page, 'refuse');
  assert.equal(await text(page, 'divisor'), '1', 'the unread root derive refuses zero');
  await click(page, 'accept');
  assert.equal(await text(page, 'divisor'), '2', 'a valid write after the refusal succeeds');
  await click(page, 'detail');
  assert.equal(await wait(page, "matrix.text('arrived')==='Detail'"), true);
  assert.equal(await text(page, 'divisor'), '2', 'the continuation receives the accepted divisor');
  assert.deepEqual(page.errors(), []);
}

async function routerValidation({page}) {
  assert.equal(await text(page, 'divisor'), '1', 'the cold counter starts at its declaration');
  await click(page, 'accept');
  assert.equal(await text(page, 'divisor'), '2', 'a valid press with an unread router derive settles');
  assert.deepEqual(page.errors(), []);
}

async function homeCounter({page, wait, server}, kind, cold) {
  const requests = () => page.evaluate("performance.getEntriesByType('resource').map(entry=>new URL(entry.name).pathname).filter(path=>path.startsWith('/regions/')).sort()");
  assert.equal(await text(page, 'count'), '1', 'Home paints the counter at its declaration');
  await click(page, 'increment');
  assert.equal(await text(page, 'count'), '2', 'Home updates its own counter');
  if (cold) {
    assert.equal(await page.evaluate('navigation.currentEntry.getState()?.router ?? null'), null,
      'Home leaves the router deferred while it only serves the counter');
    assert.deepEqual(await requests(), [server.press], 'the counter requests only its press module');
  }
  await click(page, 'detail');
  const detail = kind === 'router' ? "matrix.text('depth')==='2'" : "Boolean(matrix.node('return'))";
  assert.equal(await wait(page, detail), true, 'the link reaches a routed Detail');
  if (cold) {
    const {continuation, templates} = server.regions;
    assert.deepEqual(await requests(), [server.press, continuation, templates.home, templates.detail].sort(),
      'the first link requests the continuation and its two views');
  }
  if (kind === 'back') {
    await detailBack({page, wait});
    assert.equal(await text(page, 'count'), '2', 'Back retains the accepted Home counter');
  }
  assert.deepEqual(page.errors(), []);
}

async function detailBack({page, wait}) {
  assert.equal(await page.evaluate('location.pathname'), '/detail');
  await click(page, 'return');
  assert.equal(await wait(page, "location.pathname==='/' && matrix.text('count')!==null"), true,
    'a bare Back press returns the Detail document to Home');
  assert.deepEqual(page.errors(), []);
}

async function detailPush({page, wait}) {
  await click(page, 'detail');
  assert.equal(await wait(page, "Boolean(matrix.node('visit-other'))"), true, 'the first link opens Detail');
  await click(page, 'visit-other');
  assert.equal(await wait(page, "location.pathname==='/other' && matrix.text('other')==='Other'"), true,
    'a routed press opens a view the cold link did not fetch');
  assert.deepEqual(page.errors(), []);
}

async function formatPress({page}, kind, size, countWork) {
  const expected = kind === 'fixed' ? ['1.00', '2.00'] : ['1', '2'];
  assert.equal(await text(page, 'result'), expected[0], 'the cold derive agrees with activation');
  assert.equal(await page.evaluate("document.querySelectorAll('[data-testid=retained]').length"), size);
  if (countWork) {
    await page.evaluate(`(() => {
      const children = Object.getOwnPropertyDescriptor(Element.prototype, 'children');
      matrix.retainedChildren = 0;
      Object.defineProperty(Element.prototype, 'children', {...children, get() {
        const nodes = children.get.call(this);
        for (const node of nodes) if (node.dataset.testid === 'retained') matrix.retainedChildren++;
        return nodes;
      }});
    })()`);
    await page.call('Profiler.enable');
    await page.call('Profiler.startPreciseCoverage', {callCount:true, detailed:false});
  }
  const start = performance.now();
  await click(page, 'accept');
  const ms = performance.now()-start;
  assert.equal(await text(page, 'divisor'), '2', 'the formatting press updates the slot');
  assert.equal(await text(page, 'result'), expected[1], 'the formatting press updates the visible derive');
  assert.deepEqual(page.errors(), []);
  if (countWork) {
    const {result} = await page.call('Profiler.takePreciseCoverage');
    await page.call('Profiler.stopPreciseCoverage');
    const counts = {render:0, view:0, patch:0, helper:0, retained:await page.evaluate('matrix.retainedChildren')};
    for (const {functions} of result) {
      for (const {functionName, ranges} of functions) {
        const name = functionName === '$fixed' || functionName === '$range' ? 'helper' : functionName;
        if (Object.hasOwn(counts, name)) counts[name] += ranges[0].count;
      }
    }
    console.info('COLD_PRESS_WORK', JSON.stringify({kind, size, ...counts, ms}));
    assert.deepEqual(counts, {render:1, view:0, patch:0, helper:1, retained:0},
      'a total derive uses one scalar render and no full view or patch');
  }
}

async function refusesInvalidRange({page}) {
  assert.equal(await text(page, 'result'), '1', 'the cold range starts with one item');
  const snapshot = () => page.evaluate('matrix.records()');
  const before = await snapshot();
  await click(page, 'accept');
  assert.equal(await text(page, 'divisor'), '1', 'an invalid range refuses the press');
  assert.equal(await text(page, 'result'), '1', 'the invalid range preserves the displayed value');
  assert.deepEqual(await snapshot(), before, 'a refusing press leaves entry records intact');
  assert.deepEqual(page.errors(), []);
}

function drivenClock() {
  let now = 0, id = 0;
  const pending = new Map();
  self.exactClock = {
    now: () => now,
    set(fire, delay) {
      pending.set(++id, {fire, at: now + delay});
      return id;
    },
    clear: handle => pending.delete(handle),
  };
  self.advanceClock = at => {
    for (;;) {
      const next = [...pending].sort((a, b) => a[1].at - b[1].at)[0];
      if (!next || next[1].at > at) break;
      pending.delete(next[0]);
      now = next[1].at;
      next[1].fire();
    }
    now = at;
  };
}

async function timerHandoff({page, wait}, order, release = true) {
  const read = () => page.evaluate("['answer','phase','home-only'].map(id=>Number(matrix.text(id)))");
  const advance = at => page.evaluate(`advanceClock(${at})`);
  assert.deepEqual(await read(), [0, 0, 0], 'the cold document renders the declared counts');
  await click(page, 'arm');
  if (order === 'native') {
    assert.equal(await wait(page, "matrix.text('answer')==='1'"), true, 'the platform timer fires');
  } else {
    await advance(order === 'spent' ? 70 : 20);
    assert.deepEqual(await read(), order === 'spent' ? [1, 1, 1] : [0, 0, 0],
      'the cold timer reaches the selected state before handoff');
  }
  await click(page, 'detail');
  assert.equal(await wait(page, "location.pathname==='/detail' && !matrix.node('detail')"), true, 'the child view mounts');
  if (order === 'native') {
    const phase = Number(await text(page, 'phase'));
    assert.equal(await wait(page, `Number(matrix.text('phase'))>=${phase+2}`), true, 'the platform timer continues');
    assert.equal(await text(page, 'answer'), '1', 'the platform one-shot stays spent');
  } else if (order === 'pending') {
    await advance(39);
    assert.deepEqual(await read(), [0, 0, 0], 'pending clocks stay quiet before their deadline');
    await advance(40);
    assert.deepEqual(await read(), [1, 0, 0], 'the pending one-shot fires at its original deadline and the closed gate stays idle');
    await advance(60);
    assert.deepEqual(await read(), [1, 1, 0], 'the pending interval keeps its first deadline');
  } else {
    await advance(119);
    assert.deepEqual(await read(), [1, 1, 1], 'the spent one-shot stays spent and the interval waits for its original phase');
    await advance(120);
    assert.deepEqual(await read(), [1, 2, 1], 'the interval fires at its original phase');
  }
  const cold = await page.evaluate("fetch('/detail').then(response=>response.text())");
  if (release) assert.equal(cold.includes('const T='), false, 'a cold child with no timer writer ships no clock');
  const parsed = await page.evaluate(`new DOMParser().parseFromString(${JSON.stringify(cold)},'text/html').querySelector('[data-testid=answer]').textContent`);
  assert.equal(parsed, '0', 'a separate cold child starts from the declaration');
  assert.deepEqual(page.errors(), []);
}

async function timerHandoffWork(context, retained) {
  const {page} = context;
  await page.evaluate(`(() => {
    const forEach = Array.prototype.forEach;
    self.timerHandoffRows = 0;
    Array.prototype.forEach = function (visit, receiver) {
      if (!Function.prototype.toString.call(visit).includes('A[j].k=T[i].k===null?null:K[j];A[j].at=n+Math.max(0,T[i].at-from)')) {
        return forEach.call(this, visit, receiver);
      }
      return forEach.call(this, (...row) => {
        timerHandoffRows++;
        visit(...row);
      });
    };
  })()`);
  assert.equal(await page.evaluate("document.querySelectorAll('[data-testid=retained]').length"), retained);
  const start = performance.now();
  await timerHandoff(context, 'pending');
  const rows = await page.evaluate('timerHandoffRows');
  console.info('TIMER_HANDOFF_WORK', JSON.stringify({retained, rows, ms:performance.now()-start}));
  assert.equal(rows, 3, 'handoff visits each of the three selected timers once');
}

async function waitingClock({page}, size, cold) {
  if (cold) {
    await page.call('Profiler.enable');
    await page.call('Profiler.startPreciseCoverage', {callCount:true, detailed:false});
  }
  const start = performance.now();
  await click(page, 'press');
  assert.equal(await text(page, 'presses'), '1', 'the reachable press works beside the timers');
  await page.evaluate('new Promise(resolve=>setTimeout(resolve, 120))');
  assert.equal(await text(page, 'ticks'), '0', 'the unarmed timers fire zero times');
  if (cold) {
    const {result} = await page.call('Profiler.takePreciseCoverage');
    await page.call('Profiler.stopPreciseCoverage');
    const ticks = result.flatMap(script=>script.functions).filter(f=>f.functionName==='tick')
      .reduce((total, f)=>total+f.ranges[0].count, 0);
    const clocks = await page.evaluate(`fetch(location.href).then(r=>r.text()).then(html=>
      [...new DOMParser().parseFromString(html,'text/html').scripts].filter(s=>s.text.includes('const T=')).length)`);
    console.info('COLD_TIMER_WORK', JSON.stringify({size, clocks, ticks, firings:0, ms:performance.now()-start}));
    assert.deepEqual([clocks, ticks], [0,0], 'a cold document ships no clock when no timer can arm');
  }
}

async function cascadeClock({page, wait}) {
  assert.equal(await text(page, 'ticks'), '0');
  await click(page, 'press');
  assert.equal(await wait(page, "matrix.text('ticks')==='1'"), true,
    'a timer can arm another timer after a reachable press');
  await page.evaluate('new Promise(resolve=>setTimeout(resolve, 120))');
  assert.equal(await text(page, 'ticks'), '1', 'each armed task fires once');
  assert.deepEqual(page.errors(), []);
}

async function queryClock({page, wait}) {
  assert.equal(await page.evaluate('location.search'), '?run=yes', 'the browser loads the requested gate value');
  assert.equal(await wait(page, "matrix.text('ticks')==='1'"), true,
    'the requested query arms the cold timer');
  assert.deepEqual(page.errors(), []);
}

async function hrefFragment({page}, kind) {
  const href = () => page.evaluate("matrix.node('link').getAttribute('href')");
  const script = await page.evaluate(`fetch(location.href).then(response=>response.text()).then(html=>
    [...new DOMParser().parseFromString(html,'text/html').scripts].map(script=>script.textContent).join(''))`);
  assert.ok(script.includes('function routeHref('), 'the page activates a dynamic href');
  await click(page, 'update');
  assert.equal(await text(page, 'label'), '#heading', 'the other slot receives its authored fragment');
  const expected = {encoded:'/docs?q=%23heading', raw:'/docs#heading', unrelated:'/docs', local:'/docs'};
  assert.equal(await href(), expected[kind], 'the browser gets the settled href');
  assert.equal(script.includes('function routeHrefBase('), kind === 'raw', 'only raw fragment values select the wrapper');
  assert.deepEqual(page.errors(), []);
}

export function coldEntryTests(test, run, deadline) {
  function refuses(name, fixture, journey, assertion, options) {
    test('cold entry detects '+name, () => assert.rejects(
      () => run(journey, 'release', {fixture,...options}),
      error => error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]===assertion), deadline);
  }
  for (const mode of ['dev','release']) {
    const cold = mode==='release';
    function check(name, fixture, journey, options) {
      test('cold entry '+name+'/'+mode, () => run(journey, mode, {fixture,...options}), deadline);
    }
    check('permits a valid press with an unread router derive', 'entry-router-validation', routerValidation);
    for (const kind of ['router','back']) {
      check('keeps Home independent of Detail/'+kind, 'entry-detail-'+kind,
        context=>homeCounter(context,kind,cold));
    }
    check('direct Detail handles a bare Back press', 'entry-detail-back', detailBack, {path:'/detail'});
    check('opens a view that the link did not fetch', 'entry-detail-push', detailPush);
    check('direct Detail paints the stack depth', 'entry-detail-router', async ({page}) => {
      assert.equal(await text(page, 'depth'), '2', 'the cold and activated Detail agree on stack depth');
      assert.deepEqual(page.errors(), []);
    }, {path:'/detail'});
    for (const kind of ['fixed','range']) for (const size of [8,64]) {
      check(`total derive press/${kind}/${size}`, `entry-format-${kind}-${size}`,
        context=>formatPress(context,kind,size,cold));
    }
    check('range can refuse a press', 'entry-format-invalid-range', refusesInvalidRange);
    for (const [kind,size] of [['self',1],['cycle',2],['many',8]]) {
      check('leaves unreachable clocks idle/'+kind, 'entry-timer-'+kind, context=>waitingClock(context,size,cold));
    }
    check('a reachable timer arms another', 'entry-timer-cascade', cascadeClock);
    check('a requested query arms a timer', 'entry-timer-query', queryClock, {path:'/?run=yes'});
    check('without the query leaves its timer idle', 'entry-timer-query', context=>waitingClock(context,1,false));
  }
  refuses('a refused press with an unread derive', 'entry-router-validation-seed', routerValidation,
    'a valid press with an unread router derive settles');
  refuses('an eager routed session seed', 'entry-detail-router-seed', context=>homeCounter(context,'router',true),
    'Home leaves the router deferred while it only serves the counter');
  const chunkSeed = {
    name:'cold entry unrequested view seed', anchor:'return local?local():(',
    code:"if(!local)throw Error('Region not loaded');", before:true,
  };
  refuses('a missing unrequested view seed', 'entry-detail-push', detailPush,
    'a routed press opens a view the cold link did not fetch', {chunkSeed});
  refuses('a full view on a total derive press seed', 'entry-format-overwork-seed',
    context=>formatPress(context,'fixed',64,true), 'a total derive uses one scalar render and no full view or patch');
  refuses('a dropped query gate seed', 'entry-timer-query-seed', queryClock,
    'the requested query arms the cold timer', {path:'/?run=yes'});
  refuses('a shipped idle clock seed', 'entry-timer-query', context=>waitingClock(context,1,true),
    'a cold document ships no clock when no timer can arm');
  for (const kind of ['encoded','unrelated','raw','local']) {
    test(`cold entry selects href fragment helpers/${kind}`, () =>
      run(context=>hrefFragment(context, kind), 'release', {
        fixture:'cold-fragment-'+kind, path:kind==='encoded' ? '/?q=%23heading' : '/',
      }), deadline);
  }
  const hrefSeed = html => {
    const base = readFileSync(new URL('../../src/route-href.js', import.meta.url), 'utf8').trim();
    return once(html, base, () => base.replace('routeHref(', 'routeHrefBase(') +
      'function routeHref(raw){return routeHrefBase(raw);}');
  };
  refuses('an unneeded href wrapper seed', 'cold-fragment-unrelated', context=>hrefFragment(context,'unrelated'),
    'only raw fragment values select the wrapper', {seed:hrefSeed});
  for (const mode of ['dev', 'release']) for (const order of ['spent', 'pending', 'native']) {
    test(`cold entry hands off timers/${mode}/${order}`, () =>
      run(context => timerHandoff(context, order, mode === 'release'), mode,
        {fixture:'split-cold-timer', init:order === 'native' ? undefined : drivenClock}), deadline);
  }
  test('cold entry detects discarded timer state during handoff', async () => {
    const seed = html => once(html,
      'A[j].k=T[i].k===null?null:K[j];A[j].at=n+Math.max(0,T[i].at-from)', 'A[j].k=null;A[j].at=Infinity');
    for (const [order, reason] of [
      ['spent', 'the spent one-shot stays spent'],
      ['pending', 'the pending one-shot fires at its original deadline'],
    ]) {
      await assert.rejects(() => run(context => timerHandoff(context, order), 'release',
        {fixture:'split-cold-timer', init:drivenClock, seed}),
      error => error.code === 'ERR_ASSERTION' && error.message.startsWith(reason));
      console.info(`timer handoff seed refused/${order}: ${reason}`);
    }
  }, deadline);
  for (const [retained, suffix] of [[8, ''], [64, '-many']]) {
    test(`cold entry bounds timer handoff work/${retained}`, () =>
      run(context => timerHandoffWork(context, retained), 'release',
        {fixture:'split-cold-timer'+suffix, init:drivenClock}), deadline);
  }
  const extraVisit = (html, path) => {
    if (path !== '/') return html;
    const visit = '[0,2,3].forEach((j,i)=>{A[j].k=T[i].k===null?null:K[j];A[j].at=n+Math.max(0,T[i].at-from)})';
    const bridge = work => 'regionState.clock=(A,K,n)=>{const from=c.now();'+work+';};';
    return once(html, bridge(visit), bridge(visit+';'+visit));
  };
  refuses('extra timer handoff work', 'split-cold-timer-many', context=>timerHandoffWork(context,64),
    'handoff visits each of the three selected timers once', {init:drivenClock,seed:extraVisit});
  test('cold entry keeps its timer after an aborted first navigation', () =>
    run(async ({page, wait}) => {
      await page.evaluate("navigation.navigate('/#armed').finished");
      await click(page, 'arm');
      await page.evaluate('advanceClock(20)');
      const before = await page.evaluate('matrix.records()');
      await page.evaluate("matrix.holdNavigation('push')");
      await click(page, 'detail');
      assert.ok(await wait(page, "matrix.held?.started && matrix.options.length>0 && location.hash==='#armed'"),
        'the outside listener holds the first link before commit');
      await page.evaluate('navigation.back().finished');
      assert.ok(await page.evaluate('matrix.held.signal.aborted'), 'Back cancels the held navigation');
      await page.evaluate('matrix.held.release()');
      assert.deepEqual(await page.evaluate('matrix.records()'), before, 'the abort preserves the entries');
      await page.evaluate('advanceClock(40)');
      assert.equal(await text(page, 'answer'), '1', 'the cold timer still owns its original deadline');
      assert.equal(await text(page, 'home-only'), '1', 'the cold timer gate stays open after the abort');
      await click(page, 'detail');
      assert.equal(await wait(page, "location.pathname==='/detail' && !matrix.node('detail')"), true);
      await page.evaluate('advanceClock(120)');
      assert.equal(await text(page, 'answer'), '1', 'the later handoff keeps the spent timer');
      assert.equal(await text(page, 'phase'), '2', 'the later handoff keeps the interval phase');
      assert.deepEqual(page.errors(), []);
    }, 'release', {fixture:'split-cold-timer', init:drivenClock}), deadline);
  for (const fixture of ['split-cold-validation','cold-whole-validation'])
    test(`cold entry checks root validation/${fixture}`, () => run(rootValidation, 'release', {fixture}), deadline);
  refuses('a skipped root validation seed', 'split-cold-validation', rootValidation,
    'the unread root derive refuses zero', {seed:html=>once(html,"d0('');prepared=view();",'prepared=view();')});
  test('cold entry computes a route before navigation', () =>
    run(computedRoute, 'release', {fixture:'cold-computed-route'}), deadline);
  test('cold entry detects a missing router operation seed', async () => {
    const seed = html => once(html, 'routeMove("push", nav, "/detail")', 'omitted$&');
    await assert.rejects(() => run(computedRoute, 'release', {fixture:'cold-computed-route', seed}),
      error => error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]==='the computed route can run before the first navigation' &&
        error.actual.join().includes('omittedrouteMove is not defined'));
  }, deadline);
}
