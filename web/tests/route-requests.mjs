// Timing of the two responses and the frames they make visible, under the mobile lab profile.
import assert from 'node:assert/strict';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {brotliCompressSync, constants as zlib} from 'node:zlib';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {documentFor} from './routes-publication.mjs';
import {fixtureReady} from './support/browser.mjs';
import {inspect} from './turns/script-scope.mjs';

const root = resolve(import.meta.dir, '../..');
const duration = {data: 120, region: 180};
const seed = process.env.EXACT_ROUTE_REQUESTS_SEED;
const expectEarly = process.env.EXACT_ROUTE_REQUESTS_EARLY === '1';
const mainSource = process.env.EXACT_ROUTE_REQUESTS_MAIN_SRC;
const compress = process.env.EXACT_ROUTE_REQUESTS_ENCODING === 'br';
const frameGainMs = 100;
const median = values => values.slice().sort((a, b) => a - b)[Math.floor(values.length / 2)];
const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
const selector = id => `[data-testid="${id}"]`;
const json = path => JSON.parse(readFileSync(path, 'utf8'));
const observation = `(() => {
  const reading = self.reading = {click:null, first:null, withData:null, withFreshData:null, wave:1, error:[]};
  const element = id => document.querySelector('[data-testid="' + id + '"]');
  let queued = false;
  function observe() {
    if (queued) return;
    queued = true;
    requestAnimationFrame(time => {
      queued = false;
      const detail = element('detail');
      if (detail?.textContent !== '7' || !detail.getClientRects().length ||
          getComputedStyle(detail).visibility === 'hidden') return;
      reading.first ??= time;
      const wave = element('first')?.textContent.match(/^item\\/7#(\\d+)$/)?.[1];
      const query = new URL(location.href).searchParams.get('q') ?? '';
      if (!wave || element('second')?.textContent !== 'extra/7:' + query + '#' + wave) return;
      reading.withData ??= time;
      if (+wave === reading.wave) reading.withFreshData ??= time;
    });
  }
  new MutationObserver(observe).observe(document, {subtree:true, childList:true, characterData:true, attributes:true});
  addEventListener('pointerdown', event => {
    if (event.target.closest('[data-testid="item-link"]')) reading.pointer = event.timeStamp;
  }, true);
  addEventListener('click', event => {
    if (event.target.closest('[data-testid="item-link"]')) {
      if (!event.isTrusted) throw Error('The reading needs a trusted click');
      reading.click = event.timeStamp;
    }
  }, true);
  addEventListener('error', event => reading.error.push(event.message));
  addEventListener('unhandledrejection', event => reading.error.push(String(event.reason)));
})();`;

async function pageFor(browser, profile) {
  const {targetId, sessionId} = await browser.page();
  const send = (method, params) => browser.cdp.send(method, params, sessionId);
  const requests = [], failed = new Map(), cacheFailures = [];
  const network = ({method, params, sessionId:at}) => {
    if (at !== sessionId) return;
    if (method === 'Network.requestWillBeSent') requests.push(params);
    if (method === 'Network.loadingFailed') failed.set(params.requestId, params);
    if (method === 'Page.backForwardCacheNotUsed') cacheFailures.push(params.notRestoredExplanations);
  };
  browser.cdp.listeners.push(network);
  const page = {
    send, requests, failed, cacheFailures,
    async close() {
      browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(network), 1);
      await browser.cdp.send('Target.closeTarget', {targetId});
    },
    async evaluate(expression) {
      const {result, exceptionDetails} = await send('Runtime.evaluate', {expression, returnByValue:true, awaitPromise:true});
      if (exceptionDetails) throw Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
      return result.value;
    },
  };
  await send('Page.enable');
  await send('Network.enable');
  await send('Emulation.setCPUThrottlingRate', {rate:profile.cpu_slowdown});
  await send('Emulation.setDeviceMetricsOverride', {
    width:profile.viewport[0], height:profile.viewport[1], deviceScaleFactor:1, mobile:true,
  });
  await send('Network.emulateNetworkConditions', {
    offline:false, latency:profile.rtt_ms, connectionType:'cellular3g',
    downloadThroughput:profile.down_kbps * 125, uploadThroughput:profile.up_kbps * 125,
  });
  await send('Page.addScriptToEvaluateOnNewDocument', {source:observation});
  return page;
}

async function click(page, id) {
  const point = await page.evaluate(`(() => {
    const rect = document.querySelector(${JSON.stringify(selector(id))}).getBoundingClientRect();
    return {x:rect.left+rect.width/2, y:rect.top+rect.height/2};
  })()`);
  for (const type of ['mousePressed', 'mouseReleased']) {
    await page.send('Input.dispatchMouseEvent', {type, button:'left', clickCount:1, ...point});
  }
}

async function presented(page, condition) {
  await fixtureReady(page, 'route request timing', condition);
  // The timestamp is the first opportunity to paint. Read after two more frame callbacks.
  await page.evaluate('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');
}

async function read(page, browser, origin, site, leg, template, early = expectEarly || undefined) {
  const requests = site === 'requests';
  const ready = `Number.isFinite(reading.${requests ? 'withData' : 'first'})`;
  if (leg === 'launch') {
    await page.send('Page.navigate', {url:origin + "/items/7"});
  } else {
    await page.send('Page.navigate', {url:origin});
    await presented(page, `document.readyState === 'complete' && !!document.querySelector('${selector('item-link')}')`);
    if (leg === 'warm') {
      await click(page, 'item-link');
      await presented(page, ready);
      await click(page, 'list-link');
      await presented(page, `!!document.querySelector('${selector('item-link')}')`);
      await page.evaluate(`Object.assign(reading,{click:null,first:null,withData:null,withFreshData:null,wave:2});performance.clearResourceTimings()`);
    }
    await click(page, 'item-link');
  }
  await presented(page, requests ? 'Number.isFinite(reading.withFreshData)' : ready);
  const sample = await page.evaluate(`(() => {
    const timings = performance.getEntriesByType('resource');
    const start = ${leg === 'launch' ? '0' : 'reading.click'};
    const began = ${leg === 'launch' ? '0' : 'reading.pointer ?? start'};
    const path = entry => new URL(entry.name).pathname;
    function one(match) {
      const rows = timings.filter(row => row.startTime >= began && match(path(row)));
      if (!rows.length) return null;
      return {start:rows[0].startTime-start, end:rows[0].responseEnd-start, count:rows.length};
    }
    return {click:reading.click, first:reading.first-start,
      firstPaint:performance.getEntriesByName('first-paint','paint')[0]?.startTime ?? null,
      withData:reading.withData === null ? null : reading.withData-start,
      withFreshData:reading.withFreshData === null ? null : reading.withFreshData-start,
      head:performance.getEntriesByName('head-entry')[0]?.startTime ?? null,
      render:performance.getEntriesByName('render-entry')[0]?.startTime ?? null,
      template:one(pathname => pathname === ${JSON.stringify(template)}),
      chunks:timings.filter(row => row.startTime >= began && path(row).startsWith('/regions/')).length,
      item:one(pathname => pathname === '/api/item/7'),
      extra:one(pathname => pathname === '/api/extra/7'),
      excluded:one(pathname => pathname.startsWith('/api/closed/')), errors:reading.error};
  })()`);
  assert.deepEqual(sample.errors, [], browser.lines.join('\n'));
  assert.equal(sample.excluded, null);
  assert.ok(sample.first >= 0);
  if (leg === 'launch') assert.ok(Number.isFinite(sample.firstPaint), 'the browser recorded first paint');
  if (leg !== 'launch') assert.ok(Number.isFinite(sample.click));
  if (requests) {
    assert.equal(sample.item?.count, 1, 'one no-store item response');
    assert.equal(sample.extra?.count, 1, 'one no-store extra response');
    assert.ok(sample.withData >= sample.first);
    if (leg === 'launch' && early !== undefined) {
      assert.ok(Number.isFinite(sample.render), 'the render script has a timing mark');
      for (const request of [sample.item, sample.extra]) {
        assert.equal(request.start < sample.render, early,
          `route request starts ${early ? 'before' : 'during or after'} render (${request.start}, ${sample.render})`);
      }
    } else if (leg !== 'launch') {
      assert.ok(sample.item.start >= 0 && sample.extra.start >= 0, 'requests wait for the click');
    }
  }
  return sample;
}

async function until(check, reason) {
  const end = Date.now() + 4000;
  while (!check()) {
    if (Date.now() >= end) throw Error(reason);
    await delay(5);
  }
}

const field = id => `document.querySelector('${selector(id)}')?.textContent`;
function dataRequests(page) {
  return page.requests.filter(row => new URL(row.request.url).pathname.startsWith('/api/'));
}
function assertStarts(paths, expected) {
  assert.deepEqual(paths.slice().sort(), expected.slice().sort(), 'one transport per declared resource and owner');
}
function seedOnce(html, anchor, replacement) {
  assert.equal(html.split(anchor).length - 1, 1, `one anchor for the ${seed} seed`);
  return html.replace(anchor, replacement);
}

async function ownership(browser, origin, profile, routeCount, mode) {
  const page = await pageFor(browser, profile);
  const time = performance.now();
  try {
    received = [];
    responseCounts.clear();
    scenario = 'completed';
    await page.send('Page.navigate', {url:origin + '/items/7?q=blue'});
    await presented(page, `${field('followup')}?.startsWith('followup/') && !!${field('late')}`);
    const reading = await page.evaluate(`(() => {
      const render = performance.getEntriesByName('render-entry')[0].startTime;
      return Object.fromEntries(performance.getEntriesByType('resource')
        .filter(e=>new URL(e.name).pathname.startsWith('/api/'))
        .map(e=>[new URL(e.name).pathname,{start:e.startTime-render,end:e.responseEnd-render}]));
    })()`);
    assertStarts(received, [
      '/api/item/7', '/api/extra/7?q=blue', '/api/late/7?suffix=local',
      '/api/followup/item%2F7%231',
    ]);
    assert.equal(dataRequests(page).length, 4, 'two early sources and two late sources');
    assert.ok(reading['/api/item/7'].end < 0 && reading['/api/extra/7'].end < 0,
      'one completed reply per derived source waits for the turn');
    assert.ok(reading['/api/late/7'].start > 0 && reading['/api/followup/item%2F7%231'].start > 0,
      'state and answer inputs stay on the ordinary path');
    assert.equal(await page.evaluate(field('marker')), '/*request.transport*/');
    assert.deepEqual(await page.evaluate('reading.error'), []);
    const work = await page.evaluate('document.body.routeRequestWork ?? null');
    assert.deepEqual(work, mode === 'development' ? {prepared:2, starts:2, probes:3, promoted:2, retired:0, caught:0} : null);
    return {routeCount, mode, early:2, late:2, elapsedMs:performance.now()-time, reading, work};
  } finally { await page.close(); }
}

async function rejection(browser, origin, profile, kind, mode) {
  const page = await pageFor(browser, profile);
  scenario = kind;
  received = [];
  responseCounts.clear();
  try {
    if (['timeout','abort','abort-reply'].includes(kind)) {
      await page.send('Page.addScriptToEvaluateOnNewDocument', {source:`{
        const fetchNative = fetch;
        if (${kind === 'abort'}) addEventListener('pagehide', event => {
          sessionStorage.exit = event.persisted ? 'persisted' : 'discarded';
        }, {once:true});
        self.fetch = (url, options) => {
          const path = new URL(url, location.href).pathname;
          if (${kind === 'timeout'} && ['/api/item/7','/api/late/7'].includes(path)) {
            options = {...options, signal:AbortSignal.any([options.signal,AbortSignal.timeout(40)])};
          }
          if (${kind === 'abort-reply'} && path === '/api/item/7') {
            const injected = new AbortController();
            options = {...options, signal:AbortSignal.any([options.signal,injected.signal])};
            setTimeout(() => injected.abort(), 50);
          }
          if (${kind === 'abort'} && ['/api/item/7','/api/extra/7'].includes(path)) {
            options.signal.addEventListener('abort', () => {
              sessionStorage.ended = Number(sessionStorage.ended || 0) + 1;
            }, {once:true});
          }
          return fetchNative(url, options);
        };
      }`});
    }
    const query = kind === 'mute' ? 'mute' : 'blue';
    await page.send('Page.navigate', {url:origin + '/items/7?q=' + query});
    const early = () => dataRequests(page).filter(row => /\/api\/(?:item|extra)\/7(?:\?|$)/.test(row.request.url));
    await until(() => early().length === (kind === 'mute' ? 1 : 2), 'Derived sources started their actual transports');
    if (kind === 'abort') {
      await until(() => received.length === 2, 'The origin received both active GETs');
      assert.equal(await page.evaluate("performance.getEntriesByName('render-entry').length"), 0);
      await page.send('Page.navigate', {url:origin});
    }
    if (kind === 'abort' || kind === 'closed') {
      await presented(page, `!!document.querySelector('${selector('item-link')}')`);
      if (kind === 'abort') {
        assert.deepEqual(await page.evaluate('[sessionStorage.exit, Number(sessionStorage.ended || 0)]'),
          ['discarded', 2], 'A nonpersisted page exit aborts both pending controllers');
      } else {
        await until(() => early().every(row=>page.failed.get(row.requestId)?.canceled), 'Closed request gates cancel both pending transports');
        assertStarts(received, ['/api/item/7', '/api/extra/7?q=blue']);
      }
      assert.equal(dataRequests(page).length, 2);
      assert.deepEqual(await page.evaluate('reading.error'), []);
    } else if (kind === 'mute') {
      await presented(page, `${field('first')} === 'item/7#1' && ${field('followup')}?.startsWith('followup/')`);
      assert.equal(early().length, 1, 'a false URL gate sends nothing');
      assert.equal(await page.evaluate(field('second')), '');
    } else if (kind === 'mismatch') {
      await presented(page, `${field('first')} === 'item/8#1' && ${field('second')} === 'extra/8:green#1' &&
        ${field('followup')}?.startsWith('followup/') && !!${field('late')}`);
      await until(() => early().every(row=>page.failed.has(row.requestId)), 'Old argument requests are cancelled');
      assert.equal(dataRequests(page).filter(row=>new URL(row.request.url).pathname === '/api/item/8').length, 1);
      assert.equal(dataRequests(page).filter(row=>new URL(row.request.url).pathname === '/api/extra/8').length, 1);
      assert.deepEqual(await page.evaluate('reading.error'), []);
    } else if (kind === 'refusal') {
      await presented(page, "document.body.textContent.includes('\"reason\":\"Duplicate\"')");
      await until(() => early().every(row=>page.failed.get(row.requestId)?.canceled), 'A refused URL cancels both requests');
      assert.equal(dataRequests(page).length, 2);
      assert.equal(await page.evaluate(field('first')), undefined);
    } else {
      const failure = {timeout:'timeout', 'abort-reply':'refused'}[kind] ?? 'error';
      const late = kind === 'abort-reply' ? `${field('late')} === 'late/7#1'` : `${field('late-failure')} === '${failure}'`;
      await presented(page, `${field('failure')} === '${failure}' && (${late}) && ${field('second')} === 'extra/7:blue#1'`);
      if (kind === 'abort-reply' && mode === 'development') {
        const deliveries = await page.evaluate("document.body.exact.deliveries.filter(reply=>reply.kind==='Refused')");
        assert.equal(deliveries.length, 1, 'one typed completion for the aborted request');
        assert.equal(deliveries[0].verdict, 'Accepted');
      }
      assert.equal(early().length, 2);
      assert.equal(dataRequests(page).filter(row=>row.request.url.includes('/api/followup/')).length, 0);
      assert.deepEqual(await page.evaluate('reading.error'), []);
    }
  } finally { await page.close(); }
}

const regressions = ['controls', 'scope', 'missing-fetch', 'throwing-fetch', 'new-entry',
  'persisted', 'referer', 'kept-router', 'foreign-router', 'visit-field', 'router-field', 'formatter', 'carrier',
  'preparation', 'state-preparation', 'shared2', 'shared16', 'stamp-entry', 'route-gate', 'route-gate-reversed',
  'referer-header', 'referer-meta', 'referer-late', 'fragment', 'worker-takeover', 'same-task', 'same-task-reverse',
  'startup-query'];
const launchPath = '/items/7?q=blue';

const earlyRequests = page => page.evaluate(`(() => {
  const render = performance.getEntriesByName('render-entry')[0].startTime;
  return performance.getEntriesByType('resource')
    .filter(e=>['/api/item/7','/api/extra/7'].includes(new URL(e.name).pathname))
    .map(e=>[new URL(e.name).pathname,e.startTime-render]).sort();
})()`);

async function fragmentLaunch(browser, origin, profile, mode) {
  current = `owners8/${mode}`;
  for (const fragment of ['', '#x']) {
    scenario = fragment ? 'fragment' : undefined;
    received = [];
    responseCounts.clear();
    const page = await pageFor(browser, profile), began = performance.now();
    try {
      await page.send('Page.navigate', {url:origin+launchPath+fragment});
      await presented(page, `${field('first')} === 'item/7#1' && ${field('second')} === 'extra/7:blue#1'`);
      assert.equal(await page.evaluate('location.hash'), fragment);
      assert.deepEqual(await page.evaluate('reading.error'), []);
      assertStarts(received.filter(path => /^\/api\/(item|extra)\//.test(path)),
        ['/api/item/7', '/api/extra/7?q=blue']);
      const early = (await earlyRequests(page)).map(([path, relative]) => [path, relative < 0]);
      assert.deepEqual(early, [['/api/extra/7',true], ['/api/item/7',true]],
        'both fragment launch requests start before rendering');
      const work = await page.evaluate('document.body.routeRequestWork ?? null');
      assert.deepEqual(work, mode === 'development'
        ? {prepared:2, starts:2, probes:3, promoted:2, retired:0, caught:0} : null);
      console.error(`FRAGMENT_LAUNCH ${mode}/${fragment || 'plain'} ${JSON.stringify({early,work,elapsedMs:performance.now()-began})}`);
    } finally { await page.close(); }
  }
}

// The startup boundary's first commit drops a query name the plan does not declare with
// `replaceState` before the engine asks: the entry keeps its route and every value a row read,
// so the engine adopts the held reply and the server is asked once.
async function startupQuery(browser, origin, profile, mode) {
  current = `startup/${mode}`;
  const html = readFileSync(join(scratch, current, 'index.html'), 'utf8');
  assert.ok(html.includes('function startupBoundary(activate)') && html.includes('<script data-exact-route-requests>'),
    'the catalogue sends from its document on the startup path');
  scenario = 'startup-query';
  received = [];
  responseCounts.clear();
  const page = await pageFor(browser, profile);
  try {
    await page.send('Page.navigate', {url:origin + '/?tracking=1'});
    await presented(page, `${field('row-1')}?.includes('Entry 1') && location.search === ''`);
    assert.deepEqual(await page.evaluate('reading.error'), []);
    assert.deepEqual(received, ['/api/startup/inventory'], 'the source is asked once');
    const early = await page.evaluate(`performance.getEntriesByType('resource').filter(e=>e.name.endsWith('/api/startup/inventory'))
      .map(e=>e.startTime < performance.getEntriesByName('render-entry')[0].startTime)`);
    assert.deepEqual(early, [true], 'the launch script sends it before the activation');
    const work = await page.evaluate('document.body.routeRequestWork ?? null');
    if (mode === 'development') assert.deepEqual([work.starts, work.promoted, work.retired], [1, 1, 0], JSON.stringify(work));
    console.error(`STARTUP_QUERY ${mode} ${JSON.stringify({received, work})}`);
  } finally { await page.close(); }
}

async function regression(browser, origin, profile, mode, kind) {
  if (kind === 'fragment') return fragmentLaunch(browser, origin, profile, mode);
  if (kind === 'startup-query') return startupQuery(browser, origin, profile, mode);
  if (kind.startsWith('same-task')) {
    return heldReplies(browser, origin, profile, mode, kind.endsWith('-reverse'));
  }
  scenario = kind;
  const site = {
    controls:'controls', scope:'controls', 'visit-field':'visit', 'router-field':'router-visit',
    preparation:'preparation', 'state-preparation':'state-preparation',
  }[kind] ?? (/^(shared|route-gate)/.test(kind) ? kind : 'owners8');
  current = `${site}/${mode}`;
  const html = readFileSync(join(scratch, current, 'routes/1.html'), 'utf8');
  if (kind === 'scope') {
    assert.ok(html.includes('function controlOffer('), 'the selected document has managed change controls');
    assert.deepEqual(inspect(html).errors, [], 'selected script has no unbound names');
    return;
  }
  if (kind.endsWith('-field')) {
    assert.ok(!html.includes('data-exact-route-requests'), 'a visit field excludes startup code');
  }
  if (kind === 'formatter' || kind === 'carrier') {
    const mark = kind === 'formatter' ? origin + '/api/item/{id}' : "credentials:'omit'";
    assert.equal(html.split(mark).length - 1, 1, `${kind} is emitted once`);
    return;
  }

  const isolated = kind === 'worker-takeover' ? await cdpBrowser({needs:['perf']}) : null;
  const page = await pageFor(isolated ?? browser, profile);
  try {
    const began = performance.now();
    const reload = kind.endsWith('-router');
    let previousDocument, scope;
    if (reload) {
      const compatible = kind === 'kept-router';
      current = `${compatible ? 'owners8' : 'legacy'}/${mode}`;
      await page.send('Page.navigate', {url:origin + launchPath});
      await presented(page, `${field('followup')}?.startsWith('followup/')`);
      previousDocument = await page.evaluate('performance.timeOrigin');
      const record = await page.evaluate('navigation.currentEntry.getState()');
      assert.equal(record.router.stack.at(-1)[1], compatible ? 'detail' : 'legacy');
      scope = record.scope;
      current = `owners8/${mode}`;
    }
    if (kind === 'worker-takeover') {
      workerInstall = Promise.withResolvers();
      workerClaimed = Promise.withResolvers();
      await page.send('Page.navigate', {url:origin + '/__worker-setup'});
      await presented(page, "document.readyState === 'complete' && !!navigator.serviceWorker");
      assert.equal(await page.evaluate(`(async () => {
        const registration = await navigator.serviceWorker.register('/__route-worker.js');
        return registration.active === null && navigator.serviceWorker.controller === null;
      })()`), true, 'the installing worker waits to activate');
    }
    received = [];
    requestHeaders = [];
    responseCounts.clear();
    if (kind === 'persisted') cacheReply = Promise.withResolvers();
    if (kind.endsWith('-fetch') || kind === 'persisted') {
      const transport = {
        'missing-fetch': 'undefined',
        'throwing-fetch': "() => { throw Error('transport not installed'); }",
        persisted: `(url, options) => {
          if (['/api/item/7','/api/extra/7'].includes(new URL(url).pathname))
            options.signal.addEventListener('abort', () => self.aborts++);
          return self.nativeFetch(url, options);
        }`,
      }[kind];
      await page.send('Page.addScriptToEvaluateOnNewDocument', {source:
        `self.nativeFetch = self.fetch; self.aborts = 0; self.fetch = ${transport};`});
    }
    if (reload) await page.send('Page.reload');
    else await page.send('Page.navigate', {url:origin + (kind.startsWith('route-gate') ? '/archive/7?q=blue' :
      kind.endsWith('preparation') ? '/items/7?q=.' :
      launchPath + (kind === 'referer' ? '&discarded=opaque' : ''))});
    if (kind === 'persisted') {
      await presented(page, "document.readyState === 'complete' && !!self.parkedDocument");
      const token = await page.evaluate('self.parkedDocument');
      await until(() => received.filter(path => /^\/api\/(item|extra)\//.test(path)).length === 2,
        'the origin receives both launch GETs before the history traversal');
      assert.equal(await page.evaluate("performance.getEntriesByName('render-entry').length"), 0);
      assert.equal(await page.evaluate("performance.getEntriesByName(location.origin + '/api/item/7').length"), 0,
        'the request is still pending before the page leaves');
      await page.send('Page.navigate', {url:origin + '/__cache-away'});
      await presented(page, "location.pathname === '/__cache-away' && document.readyState === 'complete'");
      await page.evaluate('history.back()');
      await presented(page, "location.pathname === '/items/7' && !!self.parkedDocument");
      assert.deepEqual(await page.evaluate('[self.parkedDocument, self.cacheRestored]'), [token, true],
        `the same document returns from the back-forward cache (${JSON.stringify(page.cacheFailures)})`);
      assert.equal(await page.evaluate('self.aborts'), 0, 'the persisted hide keeps both launch controllers');
      cacheReply.resolve();
    }
    if (kind.startsWith('route-gate')) {
      await presented(page, `document.readyState === 'complete' && ${field('route')} === 'archive'`);
      assert.equal(await page.evaluate('self.hadLaunch'), false, 'a permanently closed route emits no startup script');
      assert.equal(await page.evaluate(field('first')), '');
      assert.deepEqual(received, []);
      await page.send('Page.navigate', {url:origin + '/items/7?q=mute'});
      await presented(page, `document.readyState === 'complete' && ${field('route')} === 'detail'`);
      assert.equal(await page.evaluate('self.hadLaunch'), true, 'a query can open the gate on detail');
      assert.deepEqual(received, [], 'a false query guard sends no request');
      await page.send('Page.navigate', {url:origin + launchPath});
      await presented(page, `${field('first')} === 'item/7#1'`);
      assertStarts(received, ['/api/item/7']);
    } else if (kind === 'worker-takeover') {
      await presented(page, `${field('first')} === 'item/7#1' && ${field('second')} === 'extra/7:blue#1' &&
        ${field('late')} === 'worker-late' && ${field('followup')} === 'worker-followup'`);
      assert.deepEqual(await page.evaluate('[self.controllerAtLaunch, self.controllerAtRender]'), [false, true]);
      assertStarts(received, seed === 'deployment-invariants' ? [] : ['/api/item/7', '/api/extra/7?q=blue']);
    } else if (kind.startsWith('shared')) {
      const count = Number(kind.slice('shared'.length));
      const paths = Array.from({length:count}, (_, index) => '/api/item/' + (index ? 'blue-' + index : '7'));
      const shown = paths.map((_, index) => field('shared-' + index));
      await presented(page, paths.map((path, index) =>
        `${shown[index]}?.startsWith(${JSON.stringify(path.slice(5) + '#')})`).join(' && '));
      assertStarts(received, paths);
      assert.ok(!html.includes('data-exact-route-requests'), 'a source two resources ask has no launch row');
      const early = await page.evaluate(`(() => {
        const render = performance.getEntriesByName('render-entry')[0].startTime;
        return performance.getEntriesByType('resource')
          .filter(entry => entry.name.includes('/api/item/') && entry.startTime < render).length;
      })()`);
      assert.equal(early, 0, 'no resource of the shared source is asked by the document');
      assert.equal(dataRequests(page).length, count, 'the engine asks each resource of the shared source once');
      const work = await page.evaluate('document.body.routeRequestWork ?? null');
      assert.equal(work, null, 'no launch work runs');
      assert.deepEqual(await page.evaluate(`[${shown}]`), paths.map(path => path.slice(5) + '#1'), 'the page shows each first answer');
      console.error(`WORK ${mode}/${kind} ${JSON.stringify({early, work, elapsedMs:performance.now()-began})}`);
      return;
    } else if (kind.endsWith('preparation')) {
      await presented(page, "document.readyState === 'complete' && performance.getEntriesByName('render-entry').length === 1");
      assert.equal(await page.evaluate("navigation.currentEntry.getState()?.router ?? null"), null,
        'the refused turn writes no router record');
      assert.equal(await page.evaluate(field('first')), '', 'the refused turn publishes no reply');
      const sent = dataRequests(page).map(row => new URL(row.request.url).pathname);
      assert.ok(sent.every(path => path === '/api/item/7') && sent.length <= 1,
        `only the derived row leaves, at most once, and the refused row never (${sent})`);
      assert.ok(received.every(path => path === '/api/item/7'), 'the refused argument sends nothing');
      assert.deepEqual(await page.evaluate('document.body.routeRequestWork ?? null'), mode === 'development'
        ? {prepared:1, starts:1, probes:0, promoted:0, retired:1, caught:0} : null, 'the refused open adopts nothing and retires the flight');
      received = [];
      responseCounts.clear();
      await page.send('Page.navigate', {url:origin + launchPath});
      await presented(page, `${field('first')} === 'item/7#1' && ${field('second')}?.startsWith('extra/7:blue#')`);
      const timing = await page.evaluate(`['/api/item/7','/api/extra/7'].map(path => performance.getEntriesByName(location.origin +
        path + (path.endsWith('extra/7') ? '?q=blue' : ''))[0].startTime < performance.getEntriesByName('render-entry')[0].startTime)`);
      assert.deepEqual(timing, [true, false], 'the derived row starts early and the engine asks the refused one');
      for (const path of ['/api/item/7', '/api/extra/7?q=blue'])
        assert.equal(received.filter(key => key === path).length, 1, `${path} is asked once`);
      assert.equal(await page.evaluate(field('second')), 'extra/7:blue#1', 'the page shows the first answer');
      return;
    } else if (kind.endsWith('-field')) {
      await presented(page, `${field('first')} === 'item/7#1'`);
      assert.equal(received.filter(path => path === '/api/item/7?tab=list').length, 1);
    } else if (kind === 'controls') {
      await presented(page, `${field('first')} === 'item/7#1' || reading.error.length`);
      assert.deepEqual(await page.evaluate('reading.error'), []);
      await click(page, 'draft');
      await page.evaluate(`document.querySelector('${selector('draft')}').select()`);
      await page.send('Input.insertText', {text:'typed edit'});
      for (const type of ['keyDown', 'keyUp'])
        await page.send('Input.dispatchKeyEvent', {type, key:'Tab', code:'Tab', windowsVirtualKeyCode:9});
      assert.equal(await page.evaluate(field('draft-result')), 'typed edit', 'trusted input and change update the model');
    } else if (reload) {
      await presented(page, `performance.timeOrigin !== ${previousDocument} && document.readyState === 'complete'`);
      await presented(page, `${field('first')} === 'item/7#1' && ${field('second')} === 'extra/7:blue#1'`);
      const record = await page.evaluate('navigation.currentEntry.getState()');
      assert.equal(record.router.stack.at(-1)[1], 'detail');
      assert.equal(record.scope === scope, kind === 'kept-router');
      assert.equal(received.filter(path => path === '/api/item/7').length, 1);
      assert.equal(received.filter(path => path === '/api/extra/7?q=blue').length, 1);
      const early = readings => {
        assert.deepEqual(readings.map(([path])=>path), ['/api/extra/7','/api/item/7']);
        return readings.map(([,relative])=>relative<0);
      };
      const restored = await earlyRequests(page);
      if (kind === 'kept-router') {
        assert.deepEqual(early(restored), [false,false], 'a restored route closes both early gates');
      } else {
        const cold = await pageFor(browser,profile);
        try {
          responseCounts.clear();
          await cold.send('Page.navigate', {url:origin + launchPath});
          await presented(cold, `${field('first')} === 'item/7#1' && ${field('second')} === 'extra/7:blue#1'`);
          assert.deepEqual(await cold.evaluate('reading.error'), []);
          const direct = await earlyRequests(cold);
          assert.deepEqual(early(direct), [true,true], 'a cold open starts both requests before rendering');
          assert.deepEqual(early(restored), [false,false], 'awaited: a foreign entry still closes both early gates');
          console.info('ROUTE_FOREIGN_REQUESTS_AWAITED', JSON.stringify({mode,restored,direct}));
        } finally { await cold.close(); }
      }
    } else if (kind === 'missing-fetch' || kind === 'throwing-fetch') {
      await presented(page, `${field('second')} === 'extra/7:blue#1' || reading.error.length`);
      assert.deepEqual(await page.evaluate('reading.error'), []);
      const outcome = kind === 'throwing-fetch' ? 'error' : 'none';
      assert.equal(await page.evaluate(field('failure')), outcome, 'the ordinary turn delivers the resource outcome');
      assert.equal(await page.evaluate(field('first')), outcome === 'none' ? 'item/7#1' : '');
      assert.equal(dataRequests(page).filter(row => row.request.url === origin + '/api/item/7').length, 1);
      if (mode === 'development') assert.equal(await page.evaluate(`(() => {
        const {work, deliveries} = document.body.exact;
        const ticket = work.find(event => new URL(event.url).pathname === '/api/item/7').ticket;
        return deliveries.filter(event => event.ticket === ticket).length;
      })()`), 1, 'the ordinary retry delivers once');
    } else {
      await presented(page, `${field('second')}?.startsWith('extra/7:blue#') && ${field('first')}?.startsWith('item/7#')`);
      const newEntry = kind === 'new-entry' || kind === 'stamp-entry';
      if (kind === 'stamp-entry') assert.ok(await page.evaluate(`self.stampEntry?.stamped &&
        stampEntry.before !== stampEntry.after && navigation.currentEntry.key === stampEntry.after`),
      'the router stamp synchronously switched to a new entry at the same address');
      const wave = newEntry ? 2 : 1;
      assert.equal(await page.evaluate(field('first')), 'item/7#' + wave);
      assert.equal(await page.evaluate(field('second')), 'extra/7:blue#' + wave);
      assert.equal(received.filter(path => path === '/api/item/7').length, wave);
      assert.equal(received.filter(path => path === '/api/extra/7?q=blue').length, wave);
      if (newEntry) assert.ok(await page.evaluate(`performance.getEntriesByName(location.origin + '/api/item/7')[0].responseEnd <
        performance.getEntriesByName('render-entry')[0].startTime`), 'the old entry already had a completed reply');
      if (kind.startsWith('referer')) {
        assert.equal(await page.evaluate('location.pathname + location.search'), launchPath);
        assert.ok(await page.evaluate(`performance.getEntriesByType('resource').filter(e=>e.name.includes('/api/item/7'))[0].startTime <
          performance.getEntriesByName('render-entry')[0].startTime`), 'canonical referrer still sends early');
        const expected = kind === 'referer' || kind === 'referer-late' && seed !== 'deployment-invariants'
          ? origin + launchPath : null;
        assert.deepEqual(requestHeaders.filter(([path]) => /^\/api\/(item|extra)\//.test(path)).map(([, ref]) => ref),
          [expected, expected], 'the startup GETs use the referrer policy in effect at dispatch');
        if (kind === 'referer-late') {
          await presented(page, `${field('late')} === 'late/7#1'`);
          assert.deepEqual(requestHeaders.filter(([path]) => path === '/api/late/7'), [['/api/late/7', null]],
            'a policy after the startup script still applies to ordinary requests');
        }
      }
    }
    assert.deepEqual(await page.evaluate('reading.error'), []);
  } catch (error) {
    const state = await page.evaluate(`({url:location.href, body:document.body?.innerText, errors:reading.error})`);
    throw new Error(`${mode}/${kind}: ${JSON.stringify({state, received})}`, {cause:error});
  } finally {
    if (kind === 'persisted') cacheReply.resolve();
    await page.close();
    await isolated?.close();
  }
}

// The document sends only what the page asks without its launch script, each request once
// (LLP 1162.000 D4). Each URL carries the queries the loader's launch walk opens.
const subsetSites = ['requests', 'owners8', 'owners64', 'controls', 'legacy', 'preparation', 'state-preparation',
  'route-gate', 'route-gate-reversed', 'shared2', 'shared16', 'notes', 'unencoded', 'apple-tabs', 'navigation-forms',
  'silent', 'literal-encoder'];
const muted = new Set(['owners8', 'owners64', 'controls', 'legacy', 'route-gate', 'route-gate-reversed']);
const subsetPaths = {'route-gate':['/items/7', '/archive/7'], 'route-gate-reversed':['/items/7', '/archive/7'],
  notes:['/', '/notes/7'], unencoded:['/', '/items/7'], 'apple-tabs':['/', '/detail', '/search', '/saved'],
  'navigation-forms':['/', '/items/7', '/settings'], 'literal-encoder':['/#abc']};
// Apps that declare no query name: the launch walk opens one query URL there.
const unqueried = new Set(['apple-tabs', 'navigation-forms']);
// The harness's replies to the apps' sources, by app; `id` is the path's segment after the source.
const appReplies = {
  startup: () => ({rows:[{id:1, label:'One'}, {id:2, label:'Two'}]}),
  'apple-tabs': () => [{id:1, title:'Product 1'}, {id:7, title:'Product 7'}],
  'navigation-forms': id => id ? {id:Number(id), title:'Item ' + id, quantity:1}
    : [1, 7].map(id => ({id, title:'Item ' + id, quantity:1})),
};
const recordFetch = `self.asked = [];
  const nativeFetch = self.fetch;
  self.fetch = (url, options = {}) => {
    const launch = !!document.currentScript?.hasAttribute('data-exact-route-requests');
    // What leaves: the URL resolved against the page, and the referrer the request carries.
    let sent = {};
    try { sent = new Request(url, options); } catch (error) { sent = {referrer:String(error)}; }
    const referrer = sent.referrer === 'about:client' ? location.href : sent.referrer;
    asked.push({url:new URL(String(url), location.href).href, method:options.method ?? 'GET',
      headers:JSON.stringify(options.headers ?? {}), referrer, referrerPolicy:sent.referrerPolicy,
      credentials:sent.credentials, redirect:sent.redirect, launch});
    return nativeFetch(url, options);
  };`;
let seeded = 0, askedWork;
const launchSeeds = {
  'launch-branch': ['?routeTop()[4][0]:"")', '?"":routeTop()[4][0])'],
  'launch-query': ['.get("q")', '.get("query")'],
  'launch-encode': ['const encode=value=>urlEncode(String(value))', 'const encode=value=>urlEncode(urlEncode(String(value)))'],
  'launch-referrer': ["credentials:'omit',referrer}", "credentials:'omit',referrer:''}"],
  'launch-unencoded': ['const urlEncode=', 'const urlEncodeSeeded='],
  'launch-silent': [')send?.();}catch{', ')void send;}catch{'],
  'launch-throw': ['try{for(const send of [', 'try{throw 0;for(const send of ['],
};
function launchSeed(html) {
  const [form, to] = launchSeeds[seed] ?? [];
  const start = html.indexOf('<script data-exact-route-requests>');
  if (!form || start < 0) return html;
  const end = html.indexOf('</script>', start);
  const script = html.slice(start, end);
  if (!script.includes(form)) return html;
  seeded++;
  return html.slice(0, start) + script.replaceAll(form, to) + html.slice(end);
}

async function asked(browser, profile, site, address) {
  current = site;
  scenario = 'subset';
  received = [];
  launchServed = false;
  responseCounts.clear();
  const page = await pageFor(browser, profile);
  try {
    await page.send('Page.addScriptToEvaluateOnNewDocument', {source:recordFetch});
    await page.send('Page.navigate', {url:origin + address});
    await presented(page, "document.readyState === 'complete'");
    // A page that encodes a segment from state shows it once its reply arrives.
    if (site.includes('unencoded') && address.startsWith('/items/')) {
      await presented(page, `${field('encoded')} === 'ready' || reading.error.length > 0`);
      assert.deepEqual(await page.evaluate('reading.error'), [], `${site} ${address}`);
    }
    if (site.includes('literal-encoder')) {
      const shown = `!!${field('encoded')}?.startsWith('x') || reading.error.length > 0`;
      await presented(page, shown).catch(async error => {
        const state = await page.evaluate(`({text:${field('encoded')}, body:document.body?.innerText, ` +
          `error:self.reading?.error, url:location.href})`);
        throw new Error(`${site} ${address}: ${JSON.stringify(state)}`, {cause:error});
      });
      assert.deepEqual(await page.evaluate('reading.error'), [], `${site} ${address}`);
    }
    let count = -1;
    while (count !== received.length) {
      count = received.length;
      await delay(400);
    }
    assert.deepEqual(await page.evaluate('reading.error'), []);
    askedWork = await page.evaluate('document.body.routeRequestWork ?? null');
    return await page.evaluate('asked');
  } finally { await page.close(); }
}

// Every inline script of each published document parses: no name the launch script shares is
// declared again in the script that imports it.
function unparsed(site) {
  const failures = [];
  for (const file of new Bun.Glob('**/*.html').scanSync(join(scratch, site))) {
    const html = readFileSync(join(scratch, site, file), 'utf8');
    for (const [, attributes, body] of html.matchAll(/<script([^>]*)>([\s\S]*?)<\/script>/g)) {
      if (/\b(src|type)=/.test(attributes)) continue;
      try { new Function(body); } catch (error) { failures.push(`${site}/${file}: ${error.message}`); }
    }
  }
  return failures;
}

async function launchSubset(browser, profile) {
  if (seed?.startsWith('launch-') && !launchSeeds[seed]) throw new Error(`the ${seed} seed changes no ` +
    'subset document; run it in the regressions whose scenarios it changes (preparation,stamp-entry)');
  const failures = [];
  let compared = 0;
  const sites = process.argv[2] === 'subset' && process.argv[3] ? process.argv[3].split(',') : subsetSites;
  // The rows open at each URL: the development launch script's `prepared` count, which is the same
  // set in both modes (a row whose gate is not false there, sent or kept).
  const open = new Map();
  for (const mode of ['development', 'release']) for (const site of sites) {
    const broken = unparsed(`${site}/${mode}`);
    failures.push(...broken);
    if (broken.length) continue;
    const queries = site === 'literal-encoder' ? [''] : unqueried.has(site) ? ['', '?q=blue']
      : ['', '?q=blue', '?q=', '?q=a%20b%26c', ...(muted.has(site) ? ['?q=mute'] : [])];
    const paths = subsetPaths[site] ?? ['/items/7'];
    for (const address of paths.flatMap(path => queries.map(query => path + query))) {
      const early = await asked(browser, profile, `${site}/${mode}`, address);
      const scripted = launchServed;
      if (mode === 'development' && scripted) open.set(`${site} ${address}`, askedWork.prepared);
      if (mode === 'development' && scripted && askedWork.caught !== 0) failures.push(`${site}/${mode} ` +
        `${address}: the launch script caught ${askedWork.caught} errors`);
      const ordinary = await asked(browser, profile, `main/${site}/${mode}`, address);
      const rows = open.get(`${site} ${address}`) ?? 0;
      if (scripted && rows && !early.some(request => request.launch)) failures.push(`${site}/${mode} ` +
        `${address}: the launch script sends nothing where ${rows} of its rows are open`);
      for (const request of early.filter(request => request.launch)) {
        compared++;
        const where = `${site}/${mode} ${address} ${request.method} ${request.url}`;
        const keys = ['url', 'method', 'headers', 'referrer', 'referrerPolicy', 'credentials', 'redirect'];
        if (!ordinary.some(other => keys.every(key => other[key] === request[key]))) {
          const same = ordinary.find(other => other.url === request.url);
          const differ = same ? keys.filter(key => same[key] !== request[key]) : ['url'];
          failures.push(`${where}: the page without its launch script does not ask it (${differ.join(', ')})`);
        }
        const times = early.filter(other => other.url === request.url).length;
        if (times !== 1) failures.push(`${where}: asked ${times} times`);
      }
    }
  }
  console.error(`LAUNCH_SUBSET ${JSON.stringify({compared, seeded})}`);
  assert.deepEqual(failures, [], 'the document sends a subset of what the page asks');
  if (sites === subsetSites) assert.ok(compared >= 100, `only ${compared} document requests were compared`);
  if (seed?.startsWith('launch-')) assert.ok(seeded > 0, `the ${seed} seed found no anchor`);
}

// Notes asks from its document (LLP 1162.000 D4): each source once a load, what the ordinary
// page asks, the same views, the save journey, history, the order of its replies, and timing.
const notesShown = `{
  self.notesShown = {};
  const frame = time => {
    const title = document.querySelector('[data-testid="title"]')?.value;
    if (document.querySelector('[data-testid="title-1"]')?.textContent) notesShown.list ??= time;
    if (title) notesShown.title ??= time;
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
}`;
async function notesPage(browser, profile, site, address) {
  current = site;
  scenario = undefined;
  received = [];
  notesAsked = [];
  notesTitles.clear();
  const page = await pageFor(browser, profile);
  await page.send('Page.addScriptToEvaluateOnNewDocument', {source:recordFetch});
  await page.send('Page.addScriptToEvaluateOnNewDocument', {source:notesShown});
  await page.send('Page.navigate', {url:origin + address});
  return page;
}
const notesView = `({list:[...document.querySelectorAll('[data-testid^="title-"]')].map(n => n.textContent),
  title:document.querySelector('[data-testid="title"]')?.value ?? null,
  error:!!document.querySelector('[data-testid="error"]'),
  launch:!!document.querySelector('script[data-exact-route-requests]'),
  work:document.body.routeRequestWork ?? null, errors:reading.error})`;
const titled = "!!document.querySelector('[data-testid=\"title\"]')?.value";
const listed = "!!document.querySelector('[data-testid=\"title-7\"]')?.textContent";
async function notesSave(page, site) {
  await page.evaluate(`(() => {const input = document.querySelector('[data-testid="title"]'); input.focus(); input.select();})()`);
  await page.send('Input.insertText', {text:'Seven, saved'});
  await click(page, 'save');
  for (let waited = 0; !notesAsked.some(key => key.startsWith('PATCH')); waited += 50) {
    if (waited > 5000) throw Error(`${site}: the save sent nothing`);
    await delay(50);
  }
  await delay(800);
}
async function notesJourney(browser, profile, site) {
  const views = {}, asked = {};
  for (const [address, ready] of [['/', listed], ['/notes/7', titled]]) {
    const page = await notesPage(browser, profile, site, address);
    try {
      await presented(page, ready);
      await delay(400);
      views[address] = await page.evaluate(notesView);
      // Each source's first start, in ms after the harness's `render-entry` mark, unrounded: a
      // start 0.4 ms before the mark rounds to -0, which is not below zero.
      const starts = await page.evaluate(`(() => {
        const entry = performance.getEntriesByName('render-entry')[0].startTime, starts = {};
        for (const e of performance.getEntriesByType('resource')) {
          const path = new URL(e.name).pathname;
          if (path.startsWith('/api/notes')) starts[path] = Math.min(starts[path] ?? Infinity, e.startTime - entry);
        }
        return starts;
      })()`);
      asked[address] = {server:notesAsked.slice(), fetches:await page.evaluate('asked'), starts};
      if (address !== '/notes/7') continue;
      // Rename the note and save: the mutation leaves once and the page shows the saved title.
      notesAsked = [];
      await notesSave(page, site);
      views.saved = await page.evaluate(notesView);
      asked.saved = notesAsked.slice();
    } finally { await page.close(); }
  }
  // Save from a note opened on `/`, then Back and Forward: the list shows the saved title, and
  // the page asks what the ordinary page asks.
  const page = await notesPage(browser, profile, site, '/');
  try {
    await presented(page, listed);
    notesAsked = [];
    await click(page, 'row-7');
    await presented(page, titled);
    await notesSave(page, site);
    await page.evaluate('history.back()');
    await presented(page, `[...document.querySelectorAll('[data-testid="title-7"]')].some(n => n.textContent === 'Seven, saved')`);
    await presented(page, `location.pathname === '/' && ${listed}`);
    await page.evaluate('history.forward()');
    await presented(page, `location.pathname === '/notes/7' && ${titled}`);
    await delay(600);
    asked.history = notesAsked.slice();
    views.history = await page.evaluate(notesView);
  } finally { await page.close(); }
  return {views, asked};
}
async function notesTiming(browser, profile, address, mode) {
  const samples = {early:[], ordinary:[]};
  for (let i = 0; i < 15; i++) for (const kind of ['ordinary', 'early']) {
    const page = await notesPage(browser, profile, `${kind === 'early' ? '' : 'main/'}notes/${mode}`, address);
    try {
      await presented(page, address === '/' ? listed : titled);
      samples[kind].push(await page.evaluate(`(() => {
        const entry = performance.getEntriesByName('render-entry')[0].startTime;
        const asks = performance.getEntriesByType('resource').filter(e => new URL(e.name).pathname.startsWith('/api/notes'));
        const shown = notesShown[${JSON.stringify(address === '/' ? 'list' : 'title')}];
        return {starts:Object.fromEntries(asks.map(e => [new URL(e.name).pathname, Math.round(e.startTime - entry)])),
          ends:Object.fromEntries(asks.map(e => [new URL(e.name).pathname, Math.round(e.responseEnd)])),
          shown:Math.round(shown), shownAfterEntry:Math.round(shown - entry)};
      })()`));
    } finally { await page.close(); }
  }
  const summary = values => {
    const sorted = values.slice().sort((a, b) => a - b);
    return {median:median(sorted), min:sorted[0], max:sorted.at(-1)};
  };
  const result = {};
  for (const kind of ['ordinary', 'early']) {
    const rows = samples[kind];
    result[kind] = {shownAfterEntry:summary(rows.map(r => r.shownAfterEntry)), shown:summary(rows.map(r => r.shown))};
    for (const path of Object.keys(rows[0].starts)) result[kind][path] = summary(rows.map(r => r.starts[path]));
    // With both replies held, the list's reply ends before the note's title shows.
    if (address !== '/') result[kind].listEndsBeforeTitle = rows.every(r => r.ends['/api/notes'] < r.shown);
  }
  return result;
}
async function notesChecks(browser, profile) {
  const failures = [], reading = {};
  for (const mode of ['release', 'development']) {
    const early = await notesJourney(browser, profile, `notes/${mode}`);
    const ordinary = await notesJourney(browser, profile, `main/notes/${mode}`);
    reading[mode] = {early, ordinary};
    const fail = what => failures.push(`${mode}: ${what}`);
    for (const address of ['/', '/notes/7']) {
      const {server, fetches} = early.asked[address];
      const counts = server.reduce((map, key) => map.set(key, (map.get(key) ?? 0) + 1), new Map());
      if ([...counts.values()].some(n => n !== 1)) fail(`${address} asks a source twice: ${server}`);
      if (JSON.stringify(server.slice().sort()) !== JSON.stringify(ordinary.asked[address].server.slice().sort()))
        fail(`${address} asks ${server}, the ordinary page ${ordinary.asked[address].server}`);
      const launched = fetches.filter(f => f.launch).map(f => new URL(f.url).pathname).sort();
      const expected = address === '/' ? ['/api/notes'] : ['/api/notes', '/api/notes/7'];
      if (JSON.stringify(launched) !== JSON.stringify(expected)) fail(`${address} launch sends ${launched}`);
      for (const path of expected) if (!(early.asked[address].starts[path] < 0))
        fail(`${address} ${path} starts ${Number(early.asked[address].starts[path]).toFixed(1)} ms after render-entry`);
      const [a, b] = [early.views[address], ordinary.views[address]].map(({work, ...view}) => view);
      if (JSON.stringify(a) !== JSON.stringify(b)) fail(`${address} shows ${JSON.stringify(a)}, ordinary ${JSON.stringify(b)}`);
      if (early.views[address].launch) fail(`${address} keeps its launch script`);
      const work = early.views[address].work;
      if (mode === 'development' && (work.starts !== expected.length || work.promoted !== work.starts || work.retired || work.caught))
        fail(`${address} launch work ${JSON.stringify(work)}`);
    }
    if (JSON.stringify(early.asked.saved) !== JSON.stringify(ordinary.asked.saved) ||
        early.asked.saved.filter(key => key.startsWith('PATCH')).length !== 1)
      fail(`the save asks ${early.asked.saved}, the ordinary page ${ordinary.asked.saved}`);
    const {work: _, ...saved} = early.views.saved;
    if (saved.title !== 'Seven, saved' || saved.error || saved.launch) fail(`after the save ${JSON.stringify(saved)}`);
    if (JSON.stringify(early.asked.history) !== JSON.stringify(ordinary.asked.history))
      fail(`history asks ${early.asked.history}, the ordinary page ${ordinary.asked.history}`);
  }
  for (const address of ['/', '/notes/7']) reading[`timing ${address}`] = await notesTiming(browser, profile, address, 'release');
  const order = reading['timing /notes/7'];
  if (!order.early.listEndsBeforeTitle || !order.ordinary.listEndsBeforeTitle) failures.push('the list reply ends after the title shows');
  console.error(`NOTES ${JSON.stringify(reading)}`);
  assert.deepEqual(failures, [], 'Notes asks from its document what its page asks');
  return reading;
}

async function heldReplies(browser, origin, profile, mode, reverse) {
  current = `ordering/${mode}`;
  scenario = undefined;
  received = [];
  responseCounts.clear();
  const page = await pageFor(browser, profile);
  const first = '/api/item/7', second = '/api/extra/7';
  const order = reverse ? [second, first] : [first, second];
  try {
    await page.send('Page.addScriptToEvaluateOnNewDocument', {source: `{
      const nativeFetch = fetch;
      const held = self.heldReplies = new Map();
      self.releaseReplies = async () => {
        const changes = [];
        const observer = new MutationObserver(records => changes.push(...records.map(record => record.target.dataset.testid)));
        for (const id of ['first', 'second']) observer.observe(document.querySelector('[data-testid="'+id+'"]'), {childList:true});
        for (const path of ${JSON.stringify(order)}) held.get(path)();
        return new Promise(done => setTimeout(() => {
          observer.disconnect();
          done({values:[${field('first')}, ${field('second')}], changes});
        }, 0));
      };
      self.fetch = async (url, options) => {
        const path = new URL(url).pathname;
        const response = await nativeFetch(url, options);
        if (!${JSON.stringify(order)}.includes(path)) return response;
        const text = await response.text();
        response.text = () => Promise.resolve(text);
        return new Promise(done => held.set(path, () => done(response)));
      };
    }`});
    await page.send('Page.navigate', {url:origin});
    await presented(page, "!!document.querySelector('[data-testid=item-link]')");
    await click(page, 'item-link');
    await presented(page, "heldReplies.size === 2 && !!document.querySelector('[data-route-navigate]')");
    assert.deepEqual(await page.evaluate(`[${field('first')}, ${field('second')}]`), ['', '']);
    assert.deepEqual(await page.evaluate('releaseReplies()'), {
      values:['item/7#1', 'extra/7:blue#1'],
      changes:reverse ? ['second', 'first'] : ['first', 'second'],
    }, 'both replies publish in delivery order before the next task');
    assertStarts(received, [first, second + '?q=blue']);
    assert.deepEqual(await page.evaluate('reading.error'), []);
  } finally { await page.close(); }
}

const scratch = mkdtempSync(join(tmpdir(), 'exact-route-requests-'));
const routes = new Map();
let current, scenario, received = [], requestHeaders = [], workerInstall, workerClaimed, cacheReply, launchServed;
let notesAsked = [];
const notesTitles = new Map();
const responseCounts = new Map();
const server = Bun.serve({
  hostname:'127.0.0.1', port:0,
  async fetch(request) {
    const url = new URL(request.url);
    const path = url.pathname;
    if (path === '/favicon.ico') return new Response(null, {status:204});
    if (path.startsWith('/api/')) {
      const key = path + url.search;
      received.push(key);
      requestHeaders.push([path, request.headers.get('referer')]);
      const wave = (responseCounts.get(key) ?? 0) + 1;
      responseCounts.set(key, wave);
      const reply = appReplies[current.split('/').at(-2)];
      if (reply) {
        await delay(duration.data);
        return Response.json(reply(path.split('/')[4]), {headers:{'Cache-Control':'no-store'}});
      }
      if (current.split('/').includes('notes')) {
        notesAsked.push(request.method + ' ' + key);
        await delay(duration.data);
        const id = path.split('/')[3];
        if (request.method === 'PATCH') notesTitles.set(id, (await request.json()).title);
        const note = id => ({id:Number(id), title:notesTitles.get(id) ?? 'Note ' + id});
        return Response.json(id ? note(id) : ['1', '7'].map(note), {headers:{'Cache-Control':'no-store'}});
      }
      if ((scenario === 'http-error' || scenario === 'throwing-fetch') && ['/api/item/7','/api/late/7'].includes(path)) return new Response('', {status:503});
      const early = /\/api\/(?:item|extra)\/7$/.test(path);
      const hold = ['abort','closed','mismatch','refusal'].includes(scenario) && early;
      // Delay only the answer. Both fetches must still pass the early-start bound.
      const lostLead = seed === 'frame' && !scenario && current === 'requests/release';
      if (scenario === 'persisted' && early) await cacheReply.promise;
      else await delay(hold ? 1000 : duration.data + (lostLead ? 200 : 0));
      const name = path.slice('/api/'.length);
      return Response.json({value:name + (url.searchParams.has('q') ? ':' + url.searchParams.get('q') : '') + '#' + wave, ok:true},
        {headers:{'Cache-Control':'no-store'}});
    }
    if (path === '/__delay-render.js') {
      await (scenario === 'worker-takeover' ? Promise.race([workerClaimed.promise, delay(2500)]) : delay(350));
      return new Response('', {headers:{'Content-Type':'text/javascript','Cache-Control':'no-store'}});
    }
    if (path === '/__worker-setup') return new Response('<!doctype html><title>Worker setup</title>');
    if (path === '/__cache-away') return new Response('<!doctype html><title>Away</title>',
      {headers:{'Content-Type':'text/html; charset=utf-8'}});
    if (path === '/__worker-install') {
      await Promise.race([workerInstall.promise, delay(8000)]);
      return new Response(null, {status:204});
    }
    if (path === '/__worker-release') {
      workerInstall.resolve();
      return new Response(null, {status:204});
    }
    if (path === '/__worker-claimed') {
      workerClaimed.resolve();
      return new Response(null, {status:204});
    }
    if (path === '/__route-worker.js') return new Response(`
      self.addEventListener('install', event => event.waitUntil(fetch('/__worker-install').then(() => self.skipWaiting())));
      self.addEventListener('activate', event => event.waitUntil(self.clients.claim()));
      self.addEventListener('fetch', event => {
        const [, api, source] = new URL(event.request.url).pathname.split('/');
        if (api === 'api') event.respondWith(Response.json({value:'worker-' + source, ok:true}));
      });
    `, {headers:{'Content-Type':'text/javascript','Cache-Control':'no-store'}});
    const site = join(scratch, current);
    if (path.startsWith('/regions/')) {
      await delay(duration.region);
      return new Response(Bun.file(join(site, path.slice(1))));
    }
    const route = documentFor(routes.get(current) ?? json(join(site, 'routes.json')), path + url.search);
    if (route.redirect) return Response.redirect(new URL(route.redirect, url), route.status);
    // Mark entry into the published activation script without adding a DOM child.
    let tagged = false;
    let html = readFileSync(join(site, route.document), 'utf8');
    if (seed === 'fragment-address' && scenario === 'fragment' && path === '/items/7') {
      const address = 'address=location.pathname+location.search;';
      html = seedOnce(html, address, 'address=location.pathname+location.search+location.hash;');
    }
    if (seed === 'shared-work' && current === 'shared16/development' && path === '/items/7') {
      html = seedOnce(html, '<head>', "<head><script>fetch('/api/item/7')</script>");
    }
    if (seed === 'persisted-exit' && scenario === 'persisted' && path === '/items/7') {
      const anchor = 'function pageExit(event){if(!event.persisted)retire();}';
      html = seedOnce(html, anchor, 'function pageExit(){retire();}');
    }
    if (seed === 'launch-ownership' && scenario === 'preparation' && url.searchParams.get('q') === 'blue') {
      html = seedOnce(html, 'try{for(const send of [', "try{fetch('/api/extra/7?q=blue');for(const send of [");
    }
    if (scenario === 'subset' && !current.startsWith('main/')) html = launchSeed(html);
    if (scenario === 'subset' && !current.startsWith('main/')) launchServed = html.includes('<script data-exact-route-requests>');
    // Seed: the launcher retires on any new entry object, a replacement among them.
    if (seed === 'launch-replace' && scenario === 'startup-query') {
      html = seedOnce(html, 'current()?.key!==launchEntry?.key', 'current()!==launchEntry');
    }
    // Seeds: Notes' launch script drops its detail row, or sends it from a timer past the entry.
    const detailRow = 'start(1,1,[routeTop()[4][0]]),';
    if (seed === 'notes-drop' && current.startsWith('notes/') && path === '/notes/7') html = seedOnce(html, detailRow, '');
    if (seed === 'notes-late' && current.startsWith('notes/') && path === '/notes/7') {
      html = seedOnce(html, detailRow, `(send=>()=>setTimeout(send,300))(${detailRow.slice(0, -1)}),`);
    }
    if (seed === 'notes-kept' && current.startsWith('notes/')) html = seedOnce(html, 'held.delete(index);return pending;', 'held.delete(index);');
    if (seed === 'launch-ownership' && scenario === 'stamp-entry' && path === '/items/7') {
      html = seedOnce(html, '&&current()?.key===launchEntry?.key', '');
    }
    const body = new HTMLRewriter().on('head', {element(element) {
      element.prepend("<script>performance.mark('head-entry')</script>", {html:true});
      const policy = '<meta name="referrer" content="no-referrer">';
      if (scenario === 'referer-meta') element.prepend(policy, {html:true});
      if (seed === 'paint' && !scenario && current === 'requests/release') {
        element.append(`<style id="paint-delay">html{visibility:hidden}</style>
          <script>setTimeout(()=>document.getElementById('paint-delay').remove(),100)</script>`, {html:true});
      }
    }}).on('script[data-exact-route-requests]', {element(element) {
      if (scenario === 'referer-late')
        element.after('<meta name="referrer" content="no-referrer">', {html:true});
      if (scenario === 'worker-takeover') element.after(`<script>{
        const worker = navigator.serviceWorker;
        self.controllerAtLaunch = !!worker.controller;
        worker.addEventListener('controllerchange', () => fetch('/__worker-claimed'), {once:true});
        fetch('/__worker-release');
      }</script>`, {html:true});
    }}).on('body script', {element(element) {
      if (tagged || element.getAttribute('type') || element.getAttribute('src') ||
          element.hasAttribute('data-exact-route-requests')) return;
      tagged = true;
      if (scenario === 'persisted') {
        // Finish loading the document while holding activation for its real history return.
        element.setAttribute('type', 'application/x-fixture-activation');
        element.after(`<script>{
          const pending = document.currentScript.previousElementSibling;
          self.parkedDocument = crypto.randomUUID();
          addEventListener('pageshow', event => {
            if (!event.persisted) return;
            self.cacheRestored = true;
            const script = document.createElement('script');
            script.text = pending.text;
            pending.replaceWith(script);
          });
        }</script>`, {html:true});
      }
      if (scenario?.startsWith('referer') || ['completed','abort','closed','mismatch','refusal','new-entry','stamp-entry',
        'missing-fetch','throwing-fetch','preparation','state-preparation','worker-takeover','foreign-router'].includes(scenario)) {
        element.before('<script src="/__delay-render.js"></script>', {html:true});
      }
      const seedCode = seed === 'duplicate' && current === 'requests/release' ? "fetch('/api/item/7');" : "";
      const replace = {
        mismatch:'/items/8?q=green', closed:'/', refusal:'/items/7?q=blue&q=red',
      }[scenario];
      const address = replace ? `history.replaceState(null,'',${JSON.stringify(replace)});` : "";
      const action = {
        'route-gate': "self.hadLaunch=!!document.querySelector('script[data-exact-route-requests]');",
        'route-gate-reversed': "self.hadLaunch=!!document.querySelector('script[data-exact-route-requests]');",
        'new-entry': "history.pushState(null,'',location.href);",
        'stamp-entry': `navigation.addEventListener('currententrychange', () => {
          const {key:before} = navigation.currentEntry, stamped = !!navigation.currentEntry.getState()?.router;
          history.pushState(null, '', location.href);
          self.stampEntry = {before, after:navigation.currentEntry.key, stamped};
        }, {once:true});`,
        'missing-fetch': 'self.fetch=self.nativeFetch;',
        'throwing-fetch': 'self.fetch=self.nativeFetch;',
        'worker-takeover': 'self.controllerAtRender=!!navigator.serviceWorker.controller;',
      }[scenario] ?? '';
      element.prepend(`performance.mark('render-entry');${address}${action}${seedCode}`, {html:true});
    }}).transform(html);
    const headers = {'Content-Type':'text/html; charset=utf-8'};
    if (scenario === 'referer-header') headers['Referrer-Policy'] = 'no-referrer';
    if (compress) {
      headers['Content-Encoding'] = 'br';
      const bytes = await new Response(body).arrayBuffer();
      return new Response(brotliCompressSync(Buffer.from(bytes), {
        params:{[zlib.BROTLI_PARAM_QUALITY]:5},
      }), {status:route.status ?? 200, headers});
    }
    return new Response(body, {status:route.status ?? 200, headers});
  },
});
const origin = server.url.origin;
function publishFixtures(source, out, mainOut, ordinary = false) {
  const publish = Bun.spawnSync([
    'cargo', 'test', '-p', 'exact-static-web', '--test', 'route_requests', 'publish_route_requests', '--', '--nocapture',
  ], {cwd:source, stderr:'inherit', env:{
    ...process.env, CARGO_INCREMENTAL:'0', EXACT_ROUTE_REQUESTS_OUT:out, EXACT_ROUTE_REQUESTS_ORIGIN:origin,
    EXACT_ROUTE_REQUESTS_TEST_ORDINARY:ordinary ? '1' : '0',
    ...(source !== root ? {CARGO_TARGET_DIR:join(root, 'target/route-requests-control')} : {}),
    ...(mainOut ? {EXACT_ROUTE_REQUESTS_MAIN_OUT:mainOut} : {}),
  }});
  console.error(publish.stdout.toString().trim());
  assert.equal(publish.exitCode, 0, 'fixture publication');
}

try {
  const mainLaunch = 'main/requests/release';
  const compareLaunch = expectEarly && (!process.argv[2] || process.argv[2] === 'requests/release') &&
    (!process.argv[3] || process.argv[3] === 'launch');
  const subset = expectEarly && !mainSource && (compareLaunch || ['subset', 'notes'].includes(process.argv[2]));
  const mainOut = (mainSource || compareLaunch || subset) && join(scratch, 'main');
  if (mainOut) {
    publishFixtures(mainSource ?? root, mainOut, undefined, !mainSource);
    routes.set(mainLaunch, json(join(scratch, mainLaunch, 'routes.json')));
  }
  publishFixtures(root, scratch, mainOut);
  const profile = Bun.TOML.parse(readFileSync(join(root, 'apps/web-fixture/bar.toml'), 'utf8')).profiles.mobile_lab;
  const browser = await cdpBrowser({needs:['perf','bfcache']});
  const reading = {browser:await browser.cdp.send('Browser.getVersion'), profile, duration,
    encoding:compress ? 'br' : 'identity', cells:{}};
  try {
    if (!process.argv[2] || process.argv[2] === 'regressions') {
      const failures = [];
      for (const mode of ['release','development']) for (const kind of regressions) {
        if (process.argv[3] && process.argv[2] === 'regressions' && !process.argv[3].split(',').includes(kind)) continue;
        try { await regression(browser, origin, profile, mode, kind); console.error(`PASS ${mode}/${kind}`); }
        catch (error) { console.error(error); failures.push(`${mode}/${kind}`); }
      }
      assert.deepEqual(failures, [], 'route request regressions');
    }
    for (const [site, mode] of [['control','release'], ['requests','release'], ['requests','development']]) {
      scenario = undefined;
      current = `${site}/${mode}`;
      if (process.argv[2] && process.argv[2] !== current) continue;
      const receipt = json(join(scratch, site, mode + '.json'));
      routes.set(current, json(join(scratch, current, 'routes.json')));
      const cell = reading.cells[current] = {bytes:receipt.files, regions:receipt.regions ?? null, legs:{}};
      const repetitions = mode === 'release' ? 5 : 1;
      for (const leg of ['cold', 'warm', 'launch']) {
        if (process.argv[3] && process.argv[3] !== leg) continue;
        console.error(`${current}/${leg} (${repetitions} samples)`);
        cell.legs[leg] = [];
        const compare = compareLaunch && current === 'requests/release' && leg === 'launch';
        const ordinary = [];
        const candidate = current;
        for (let i = 0; i < repetitions; i++) {
          if (compare) {
            current = mainLaunch;
            const baseline = await pageFor(browser, profile);
            try {
              received = [];
              responseCounts.clear();
              ordinary.push(await read(baseline, browser, origin, site, leg, null, false));
            } finally { await baseline.close(); }
          }
          current = candidate;
          const page = await pageFor(browser, profile);
          try {
            received = [];
            responseCounts.clear();
            const sample = await read(page, browser, origin, site, leg, receipt.regions?.templates?.detail ?? null);
            if (site === 'requests') {
              const expected = [leg === 'launch' ? '/api/extra/7?q=' : '/api/extra/7?q=blue', '/api/item/7'];
              assert.deepEqual(received.slice().sort(), Array.from({length:leg === 'warm' ? 2 : 1}, () => expected).flat().sort());
            }
            cell.legs[leg].push(sample);
          } catch (error) {
            const pageState = await page.evaluate(`({url:location.href, body:document.body?.innerText, reading:self.reading,
              resources:performance.getEntriesByType('resource').map(e=>e.name)})`);
            throw new Error(`${current}/${leg}/${i + 1}: ${JSON.stringify({pageState, received})}`, {cause:error});
          } finally { await page.close(); }
        }
        if (compare) {
          const withAnswers = median(cell.legs.launch.map(sample => sample.withFreshData));
          const ordinaryWithAnswers = median(ordinary.map(sample => sample.withFreshData));
          const firstPaint = median(cell.legs.launch.map(sample => sample.firstPaint));
          const paints = ordinary.map(sample => sample.firstPaint);
          const ordinaryFirstPaint = median(paints);
          const paintSpread = Math.max(...paints) - Math.min(...paints);
          reading.launch = {ordinary, withAnswers, ordinaryWithAnswers, gain:ordinaryWithAnswers - withAnswers,
            firstPaint, ordinaryFirstPaint, paintSpread};
          const failures = [];
          if (firstPaint > ordinaryFirstPaint + paintSpread) failures.push(
            `first paint ${firstPaint} ms exceeds the previous median ${ordinaryFirstPaint} ms plus its spread ${paintSpread} ms`);
          if (reading.launch.gain < frameGainMs) failures.push(
            `first frame with both answers must gain at least ${frameGainMs} ms (${ordinaryWithAnswers} → ${withAnswers} ms)`);
          assert.deepEqual(failures, [], 'paired launch bounds');
        }
      }
      if (site === 'requests') {
        const page = await pageFor(browser, profile);
        try {
          received = [];
          await page.send('Page.navigate', {url:origin});
          await presented(page, `document.readyState === 'complete' && !!document.querySelector('${selector('protected-link')}')`);
          await click(page, 'protected-link');
          await presented(page, `location.pathname === '/' && location.search === '?q=guarded' &&
            !!document.querySelector('${selector('item-link')}')`);
          assert.deepEqual(received, [], 'authored navigation redirects before sending protected data');
          assert.deepEqual(await page.evaluate('reading.error'), []);
          responseCounts.clear();
          await page.send('Page.navigate', {url:origin + '/protected'});
          await presented(page, `${field('protected')} === 'secret#1'`);
          assert.deepEqual(received, ['/api/secret'], 'a direct open takes its ordinary resource path');
          assert.deepEqual(await page.evaluate('reading.error'), []);
        } catch (error) {
          const address = await page.evaluate('location.pathname + location.search');
          throw new Error(`${current} redirect settled at ${address}`, {cause:error});
        } finally { await page.close(); }
      }
    }
    if (subset && process.argv[2] !== 'notes') await launchSubset(browser, {...profile, cpu_slowdown:1, rtt_ms:0, down_kbps:100000, up_kbps:100000});
    if (process.argv[2] === 'notes') reading.notes = await notesChecks(browser, profile);
    if (expectEarly && (!process.argv[2] || process.argv[2] === 'ownership')) {
      reading.ownership = [];
      const leaving = await cdpBrowser({needs:['perf'], args:['--disable-back-forward-cache']});
      try {
        for (const routeCount of [8,64]) for (const mode of ['release','development']) {
          current = `owners${routeCount}/${mode}`;
          routes.set(current, json(join(scratch, current, 'routes.json')));
          if (routeCount === 8) for (const kind of ['closed','mismatch','abort','refusal','mute','http-error','timeout','abort-reply']) {
            if (process.env.EXACT_ROUTE_REQUESTS_CASE && process.env.EXACT_ROUTE_REQUESTS_CASE !== kind) continue;
            console.error(`${current}/${kind}`);
            await rejection(kind === 'abort' ? leaving : browser, origin, profile, kind, mode);
          }
          if (!process.env.EXACT_ROUTE_REQUESTS_CASE) {
            console.error(`${current}/completed`);
            reading.ownership.push(await ownership(browser, origin, profile, routeCount, mode));
          }
        }
      } finally { await leaving.close(); }
    }
  } finally { await browser.close(); console.log(JSON.stringify(reading, null, 2)); }
} finally {
  await server.stop(true);
  rmSync(scratch, {recursive:true, force:true});
}
