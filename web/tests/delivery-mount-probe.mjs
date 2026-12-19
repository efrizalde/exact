import {expect} from 'bun:test';
import {readFileSync} from 'node:fs';
import {loadavg} from 'node:os';
import {fixtureReady} from './support/browser.mjs';
import {once} from './support/differential.mjs';
import {traceStart} from './bar-driver.mjs';
import {functionEntries} from './turn-journey-probe.mjs';

const profile = Bun.TOML.parse(readFileSync(new URL('../../apps/web-fixture/bar.toml', import.meta.url),
  'utf8')).profiles.mobile_lab;
const repeats = 15;

// Install before the document so event listeners that hold the original
// capture function are timed as well as calls made through the session.
function timeReceipt() {
  const add = navigation.addEventListener;
  navigation.addEventListener = function (name, listener, ...options) {
    if (name !== 'navigate' && name !== 'currententrychange') {
      return add.call(this, name, listener, ...options);
    }
    return add.call(this, name, function (...args) {
      return globalThis.mountProbe ? mountProbe.outer(listener, this, args) : listener.apply(this, args);
    }, ...options);
  };
}

function observe(counted) {
  let reading, discovery = 0, resolving = false, path = false, depth = 0, scheduling = false;
  const readNodes = row => row.candidates + row.ancestors + row.visited + row.scanned + row.closest;
  const scroll = routeScrollers, locate = routeNode, key = routePath, run = turn;
  const measure = (name, fn) => {
    if (!reading || counted) return fn();
    const start = performance.now();
    try { return fn(); }
    finally { reading[name] += performance.now() - start; }
  };
  const outer = (fn, receiver, args) => {
    if (!reading || counted || depth) return fn.apply(receiver, args);
    depth++;
    try { return measure('ms', () => fn.apply(receiver, args)); }
    finally { depth--; }
  };
  turn = (...args) => outer(run, null, args);
  const frame = globalThis.requestAnimationFrame;
  const restore = routeScrollRestore;
  globalThis.requestAnimationFrame = cb => frame(scheduling ? (...args) => outer(cb, null, args) : cb);
  routeScrollRestore = (...args) => {
    scheduling = true;
    try { return outer(restore, null, args); }
    finally { scheduling = false; }
  };
  const parent = Object.getOwnPropertyDescriptor(Node.prototype, 'parentElement');
  const children = Object.getOwnPropertyDescriptor(Element.prototype, 'children');
  if (counted) {
    Object.defineProperty(Node.prototype, 'parentElement', {...parent, get() {
      if (reading && discovery) reading.ancestors++;
      if (reading && path) reading.pathParents++;
      return parent.get.call(this);
    }});
    Object.defineProperty(Element.prototype, 'children', {...children, get() {
      const values = children.get.call(this);
      if (reading && discovery) {
        reading.visited++;
        reading.scanned += values.length;
      }
      if (reading && resolving) reading.resolutionReads += values.length;
      return values;
    }});
    const dataset = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'dataset');
    Object.defineProperty(HTMLElement.prototype, 'dataset', {...dataset, get() {
      const values = dataset.get.call(this);
      if (!reading || !resolving) return values;
      return new Proxy(values, {get(target, key) {
        if (key === 'k') reading.comparisons++;
        return target[key];
      }});
    }});
    const closest = Element.prototype.closest;
    Element.prototype.closest = function (...args) {
      if (reading && discovery) reading.closest++;
      return closest.apply(this, args);
    };
    const position = Node.prototype.compareDocumentPosition;
    Node.prototype.compareDocumentPosition = function (node) {
      if (reading && discovery) reading.orderChecks++;
      return position.call(this, node);
    };
    for (const proto of [Element.prototype, Document.prototype]) {
      const query = proto.querySelectorAll;
      proto.querySelectorAll = function (...args) {
        const nodes = query.apply(this, args);
        if (reading && discovery) reading.candidates += nodes.length;
        return nodes;
      };
    }
    if (typeof routeScrollNodes !== 'undefined') {
      const entries = routeScrollNodes[Symbol.iterator].bind(routeScrollNodes);
      routeScrollNodes[Symbol.iterator] = function* () {
        for (const pair of entries()) {
          if (reading && discovery) reading.candidates++;
          yield pair;
        }
      };
    }
  }
  const offsets = Object.fromEntries(['scrollLeft', 'scrollTop'].map(name =>
    [name, Object.getOwnPropertyDescriptor(Element.prototype, name)]));
  for (const [name, descriptor] of Object.entries(offsets)) {
    Object.defineProperty(Element.prototype, name, {...descriptor, set(value) {
      if (!reading) return descriptor.set.call(this, value);
      if (!counted) return measure('writeMs', () => descriptor.set.call(this, value));
      const before = descriptor.get.call(this);
      descriptor.set.call(this, value);
      reading.setters++;
      if (before === value) reading.same++;
      if (descriptor.get.call(this) !== before) reading.changed++;
    }});
  }
  routePath = (...args) => {
    path = true;
    try { return measure('pathMs', () => key(...args)); }
    finally { path = false; }
  };
  routeNode = (...args) => {
    resolving = true;
    try { return measure('resolveMs', () => locate(...args)); }
    finally { resolving = false; }
  };
  const discover = (fn, args) => {
    if (!reading) return fn(...args);
    if (discovery++) {
      try { return fn(...args); }
      finally { discovery--; }
    }
    const before = readNodes(reading);
    try { return measure('discoveryMs', () => fn(...args)); }
    finally {
      reading.passes.push(readNodes(reading) - before);
      discovery--;
    }
  };
  routeScrollers = (...args) => discover(scroll, args);
  if (typeof routeScrollReset !== 'undefined') {
    const reset = routeScrollReset;
    routeScrollReset = (...args) => discover((...parameters) => Array.from(reset(...parameters)), args);
  }

  globalThis.mountProbe = {
    outer,
    begin() {
      reading = {candidates: 0, ancestors: 0, visited: 0, scanned: 0, orderChecks: 0, closest: 0, pathParents: 0,
        resolutionReads: 0, comparisons: 0, setters: 0, changed: 0, same: 0, ms: 0, discoveryMs: 0,
        pathMs: 0, resolveMs: 0, writeMs: 0, passes: []};
    },
    end() {
      const result = reading;
      reading = null;
      result.restMs = Math.max(0, result.ms - result.discoveryMs - result.pathMs -
        result.resolveMs - result.writeMs);
      return result;
    },
  };
}

function countFailures({size, strips, push, back}) {
  const shown = strips ? size + 1 : 1;
  const failures = [];
  for (const [operation, reading, scrollers] of [['push', push, shown + 2], ['Back', back, shown + 1]]) {
    // One departing snapshot and up to two arriving passes, at a fixture
    // depth of eight. Neither reads an ordinary row to discover a scroller.
    const discovery = reading.candidates + reading.ancestors + reading.visited + reading.scanned + reading.closest;
    if (discovery > 8 * scrollers || reading.orderChecks) {
      failures.push(`${size} ${operation}: discovery reads ${discovery} for ${scrollers} scrollers`);
    }
    // Captured paths have at most eight components. Restore may also read
    // the focus path and the detail path independent of the row count.
    const resolution = reading.resolutionReads + reading.comparisons;
    if (resolution > 16 * scrollers) {
      failures.push(`${size} ${operation}: path reads ${resolution} for ${scrollers} scrollers`);
    }
  }
  return failures;
}

const median = rows => {
  const ordered = [...rows].sort((a, b) => a - b);
  return ordered[Math.floor(ordered.length / 2)];
};

function seedPublication(html, seed) {
  const discovery = 'function routeScrollers(){';
  if (seed === 'empty') return once(html, discovery, discovery + 'return [];');
  if (seed === 'scan') return once(html, discovery, discovery +
    '(function walk(node){if(node.hidden||node.inert)return;for(const child of node.children)walk(child);})(typeof $c==="undefined"?r:$c.r);');
  return once(html, ',index);', ',new Map());');
}

async function timeFallback({page, call}, size, get, frames) {
  await call('Emulation.setDeviceMetricsOverride', {width:390, height:844, deviceScaleFactor:1, mobile:true});
  await call('Emulation.setCPUThrottlingRate', {rate:profile.cpu_slowdown});
  await call('Page.navigate', {url:page.url});
  await fixtureReady(page, 'split list', `!!${get('first')}?.onclick`);
  if (size === 64) await page.evaluate(`${get('load-rows')}.click()`);
  expect(await page.evaluate(`document.querySelectorAll('[data-testid^="list-row-"]').length`)).toBe(size);
  await page.evaluate(frames);
  const finish = await traceStart(page, ['blink.user_timing']);
  let trace;
  try {
    for (let i = 0; i < repeats; i++) {
      await page.evaluate(`${get('list-scroll')}.scrollTop=150;${get('first')}.click()`);
      await fixtureReady(page, 'detail position', 'location.pathname==="/first"');
      await page.evaluate(frames);
      await page.evaluate(`performance.mark('back-start-${i}');history.back()`);
      await fixtureReady(page, 'split list return', 'location.pathname==="/"');
      await page.evaluate(frames);
      await page.evaluate(`void performance.mark('back-end-${i}')`);
      expect(await page.evaluate(`${get('list-scroll')}.scrollTop`)).toBe(150);
    }
  } finally { trace = await finish(); }
  const script = tracedBacks(trace, page.scriptURL, repeats);
  return {size, scriptMs:median(script), script};
}

function tracedBacks(trace, url, cycles) {
  return Array.from({length: cycles}, (_, i) => {
    const begin = trace.filter(e => e.name === 'back-start-' + i && e.cat === 'blink.user_timing');
    const end = trace.filter(e => e.name === 'back-end-' + i && e.cat === 'blink.user_timing');
    expect(begin).toHaveLength(1);
    expect(end).toHaveLength(1);
    const calls = trace.filter(e => e.name === 'FunctionCall' && e.ph === 'X' &&
      e.args?.data?.url === url && e.pid === begin[0].pid && e.tid === begin[0].tid &&
      e.ts >= begin[0].ts && e.ts < end[0].ts).sort((a, b) => a.ts - b.ts);
    expect(calls.length, 'application script calls during Back').toBeGreaterThan(0);
    let through = 0, total = 0;
    for (const {ts, dur} of calls) {
      total += Math.max(0, ts + dur - Math.max(through, ts));
      through = Math.max(through, ts + dur);
    }
    return total / 1000;
  });
}

async function virtualRemoval({page}, get, frames) {
  await page.load();
  await page.evaluate(frames);
  const row = get('virtual-row');
  expect(await page.evaluate(`window.evicted=${row};evicted.scrollTop=60;evicted.scrollTop`)).toBe(60);
  await page.evaluate(`${get('previous')}.click()`);
  expect(await page.evaluate('evicted.isConnected')).toBe(false);
  expect(await page.evaluate('virtualEvictions'), 'the virtual list removed its scroller via early eviction').toBe(1);
  await page.evaluate(`${get('fill')}.click()`);
  await fixtureReady(page, 'mounted replacement row', `!!${row}`);
  await page.evaluate(`${get('away')}.click()`);
  await fixtureReady(page, 'selected tab', 'location.pathname==="/away"');
  await page.evaluate(frames);
  await page.evaluate(`${get('home')}.click()`);
  await fixtureReady(page, 'returned tab', `location.pathname==="/" && !!${row}`);
  await page.evaluate(frames);
  expect(await page.evaluate(`[${row}!==evicted,${row}.scrollTop,evicted.isConnected,errors]`))
    .toEqual([true,0,false,[]]);
}

async function membership({page}, get, frames) {
  await page.load();
  await page.evaluate(frames);
  const click = id => page.evaluate(`${get(id)}.click()`);
  const svg = get('svg-pane'), scroller = get('svg-scroll');
  await page.evaluate(`(() => {
    const code=${get('markup')}.querySelector('[data-k^=m]');
    const style=document.createElement('style');
    style.textContent='[data-k='+CSS.escape(code.dataset.k)+']{height:18px!important;overflow:auto!important;line-height:64px!important;display:block!important}';
    document.head.append(style);
    code.scrollTop=34;
    window.auxiliary=code;
  })()`);
  expect(await page.evaluate('auxiliary.scrollTop')).toBe(34);
  const key = await page.evaluate('auxiliary.dataset.k');
  await click('open');
  await fixtureReady(page, 'detail route', 'location.pathname==="/detail"');
  await page.evaluate(frames);
  const saved = await page.evaluate(`navigation.entries().at(-2).getState().scroll.nodes
    .find(([path])=>path.at(-1)===${JSON.stringify(key)})?.slice(1,3)`);
  expect(saved, 'auxiliary scroller was captured').toEqual([0,34]);
  await page.evaluate('auxiliary.scrollTop=0;history.back()');
  await fixtureReady(page, 'root route', 'location.pathname==="/"');
  await page.evaluate(frames);
  expect(await page.evaluate('auxiliary.scrollTop'), 'auxiliary scroller was restored').toBe(34);

  await page.evaluate(`${scroller}.scrollTop=320;window.keptScroller=${scroller}`);
  await click('away');
  await fixtureReady(page, 'selected tab', 'location.pathname==="/away"');
  await page.evaluate(frames);
  expect(await page.evaluate(`[${svg}.inert, keptScroller.scrollTop]`), 'covered SVG keeps its scroll offset')
    .toEqual([true,320]);
  await page.evaluate(`
    window.backFrame=requestAnimationFrame;
    window.backCallbacks=[];
    requestAnimationFrame=fn=>backCallbacks.push(fn);`);
  await click('home');
  await fixtureReady(page, 'returned tab', 'location.pathname==="/"');
  const returned = await page.evaluate(`(() => {
    const unregistered=keptScroller.cloneNode(true);
    keptScroller.after(unregistered);
    unregistered.scrollTop=420;
    const before=unregistered.scrollTop;
    requestAnimationFrame=backFrame;
    backCallbacks.forEach(fn=>fn(performance.now()));
    return [keptScroller===${scroller},keptScroller.scrollTop,before,unregistered.scrollTop];
  })()`);
  expect(returned.slice(0, 2), 'returning tab keeps the owned scroller at 320').toEqual([true,320]);
  expect(returned.slice(2), 'returning tab resets an unregistered scroller').toEqual([420,0]);
  expect(await page.evaluate('errors')).toEqual([]);
}

export function registerMountTests({test, modes, withDeliveryPage, get, frames}) {
  for (const mode of modes) {
    const read = (size, {seed, counted = true, strips = true, churn = 0, cycles = 1,
      fixture = 'mount', wide = false, duplicate = false, indexed, pure = false} = {}) =>
      withDeliveryPage(fixture + '/' + mode, async ({page, call, held, reply}) => {
        await call('Emulation.setDeviceMetricsOverride', {width: wide ? 1024 : 390, height: 844,
          deviceScaleFactor: 1, mobile: !wide});
        await call('Emulation.setCPUThrottlingRate', {rate: profile.cpu_slowdown});
        if (pure) await page.load();
        else {
          if (!counted) await call('Page.addScriptToEvaluateOnNewDocument', {source: `(${timeReceipt})()`});
          const {turn} = await functionEntries(page, ['turn']);
          if (indexed !== undefined) {
            expect(turn.scriptSource.includes('const index=saved&&new Map()'), 'selected resolver').toBe(indexed);
          }
          await call('Profiler.stopPreciseCoverage');
          const {breakpointId} = await call('Debugger.setBreakpoint', {location: turn.location,
            condition: `((${observe})(${counted}),false)`});
          await page.evaluate(`${get('previous')}.click()`);
          await call('Debugger.removeBreakpoint', {breakpointId});
          await call('Debugger.disable');
          expect(await page.evaluate('typeof mountProbe')).toBe('object');
        }
        const click = id => page.evaluate(`${get(id)}.click()`);
        if (!strips) await click('strips');
        await click('fill-' + size);
        for (let i = 0; i < churn; i++) {
          await click('previous');
          await click('fill-' + size);
        }
        expect(await page.evaluate(`${get('catalogue')}.children.length`)).toBe(size + (fixture === 'mount-sibling' ? 1 : 0));
        await page.evaluate(frames);
        const offsets = [['scroller', 0, 80]];
        if (strips) offsets.push(['strip-0', 20, 0], ['strip-1', 35, 0]);
        if (fixture === 'mount-sibling') offsets.push(['peer', 0, 35]);
        const setup = `(() => {
          const offsets = ${JSON.stringify(offsets)};
          return offsets.map(([id,x,y]) => {
            const node = document.querySelector('[data-testid="'+id+'"]');
            node.scrollLeft=x; node.scrollTop=y;
            const path=[];
            for(let at=node; at!==document.body; at=at.parentElement) path.unshift(at.dataset.k);
            return [path,node.scrollLeft,node.scrollTop];
          });
        })()`;
        const actual = `(${JSON.stringify(offsets)}).map(([id]) => {
          const {scrollLeft,scrollTop}=document.querySelector('[data-testid="'+id+'"]');
          return [scrollLeft,scrollTop];
        })`;
        const expectedOffsets = offsets.map(([, x, y]) => [x, y]);
        const pushes = [], backs = [];
        const positions = `['strip-0','strip-1'].map(id => {
          const row = document.querySelector('[data-testid="'+id+'"]').parentElement;
          return Array.from(row.parentElement.children).indexOf(row);
        })`;
        const finishTrace = pure ? await traceStart(page, ['blink.user_timing']) : null;
        let outcome, detail, replies = 0, trace;
        try { for (let i = 0; i < cycles; i++) {
          const before = strips ? await page.evaluate(positions) : null;
          const expected = await page.evaluate(setup);
          expect(expected.map(([, x, y]) => [x, y])).toEqual(expectedOffsets);
          const order = await page.evaluate(`Array.from(document.querySelectorAll('[data-testid=scroller],[data-testid^=strip-]'),node=>node.dataset.k)`);
          await page.evaluate(`${pure ? '' : 'mountProbe.begin();'}${get('open')}.click()`);
          await fixtureReady(page, 'shown detail', `location.pathname==='/detail' && ${get('reply')}?.closest('[inert]')===null`);
          await page.evaluate(frames);
          if (!pure) pushes.push(await page.evaluate('mountProbe.end()'));
          if (await page.evaluate(`${get('status')}?.textContent==='Waiting'`)) {
            const request = await held('', replies++);
            await reply(request, 'Delivered');
          }
          await fixtureReady(page, 'mounted reply', `${get('answer')}?.textContent==='Delivered'`);
          if (i === 0) {
            expect(await page.evaluate(`${get('reply')}.textContent.includes('/*control.mount*/')`)).toBe(true);
          }
          if (strips && !wide) await click('flip');
          const saved = await page.evaluate('navigation.entries()[navigation.currentEntry.index-1].getState().scroll.nodes');
          if (!wide) {
            await page.evaluate(`(() => {
              const covered=${get('catalogue')}.closest('[inert]')??${get('catalogue')};
              const wasHidden=covered.hidden, display=covered.style.display;
              covered.hidden=false; covered.style.setProperty('display','block','important');
              for(const [id] of ${JSON.stringify(offsets)}) {
                const node=document.querySelector('[data-testid="'+id+'"]');
                node.scrollLeft=0; node.scrollTop=0;
              }
              covered.hidden=wasHidden;covered.style.display=display;
              ${get('detail-scroll')}.scrollTop=45;
            })()`);
            expect(await page.evaluate(actual)).toEqual(offsets.map(() => [0, 0]));
          } else {
            expect(await page.evaluate(`innerWidth>=900 && getComputedStyle(${get('catalogue')}).visibility==='visible'`)).toBe(true);
          }
          if (duplicate) await page.evaluate(`
            window.backFrame=requestAnimationFrame;
            window.backCallbacks=[];
            requestAnimationFrame=fn=>backCallbacks.push(fn);`);
          const start = pure ? `performance.mark('back-start-${i}');` : 'mountProbe.begin();';
          await page.evaluate(start + 'history.back()');
          await fixtureReady(page, 'returned catalogue',
            `location.pathname==='/' && !${get('catalogue')}?.closest('[inert]')`);
          if (duplicate) {
            const target = strips ? get('strip-0') : get('scroller');
            const result = await page.evaluate(`(() => {
              const original=${target}, first=original.cloneNode(true);
              original.before(first);
              const held=backCallbacks;
              requestAnimationFrame=backFrame;
              held.forEach(fn=>fn(performance.now()));
              const offsets=[first.scrollLeft,first.scrollTop,original.scrollLeft,original.scrollTop];
              first.remove();
              original.scrollLeft=offsets[0]; original.scrollTop=offsets[1];
              return [held.length,offsets];
            })()`);
            expect(result[0], 'Back frame was held').toBeGreaterThan(0);
            expect(result[1], 'first duplicate receives saved offset').toEqual(strips ? [20,0,0,0] : [0,80,0,0]);
          }
          await page.evaluate(frames);
          if (pure) await page.evaluate(`void performance.mark('back-end-${i}')`);
          else backs.push(await page.evaluate('mountProbe.end()'));
          const restored = await page.evaluate(actual);
          const after = strips ? await page.evaluate(positions) : null;
          outcome = {expected, saved, restored, expectedOffsets, order, before, after};
          if (i + 1 === cycles && counted && !pure && !wide && !duplicate) {
            await page.evaluate('history.forward()');
            await fixtureReady(page, 'Forward detail', `location.pathname==='/detail' && ${get('reply')}?.closest('[inert]')===null`);
            await page.evaluate(frames);
            detail = await page.evaluate(`${get('detail-scroll')}.scrollTop`);
          }
        } } finally { if (finishTrace) trace = await finishTrace(); }
        expect(await page.evaluate('errors')).toEqual([]);
        const assertOutcome = () => {
          expect(outcome.saved, 'saved scroller paths').toHaveLength(strips ? size + 1 : offsets.length);
          expect(outcome.saved[0].slice(0, 3)).toEqual(outcome.expected[0]);
          for (const record of outcome.expected.slice(1)) {
            expect(outcome.saved.find(([path]) => path.at(-1) === record[0].at(-1))?.slice(0, 3)).toEqual(record);
          }
          expect(outcome.restored, 'Back restores the perturbed offsets').toEqual(outcome.expectedOffsets);
          if (strips) {
            expect(outcome.after).toEqual(wide ? outcome.before : outcome.before.map(index => size - 1 - index));
            expect(outcome.saved.map(([path]) => path.at(-1))).toEqual(outcome.order);
          }
          if (counted && !pure && !wide && !duplicate) expect(detail, 'Forward restores the detail offset').toBe(45);
        };
        if (seed === 'empty') {
          expect(assertOutcome).toThrow('saved scroller paths');
          expect(outcome.restored).toEqual(offsets.map(() => [0, 0]));
          expect(detail).toBe(0);
        } else {
          assertOutcome();
        }
        const summary = values => Object.fromEntries(Object.keys(values[0]).map(name =>
          [name, name === 'passes' ? values[0].passes : median(values.map(row => row[name]))]));
        if (pure) {
          const script = tracedBacks(trace, page.scriptURL, cycles);
          return {size, scriptMs: median(script), script};
        }
        return {size, strips, push: summary(pushes), back: summary(backs)};
      }, seed ? html => seedPublication(html, seed) : undefined);

    test(mode + ' Back scroll saves, restores and bounds mounted scrollers', async () => {
      const rows = [];
      for (const size of [8, 64]) {
        rows.push(await read(size), await read(size, {strips: false}));
      }
      const churn = await read(64, {churn: 8});
      console.log(`BACK_COUNTS ${mode} ${JSON.stringify({rows, churn})}`);
      if (process.env.EXACT_BACK_BASELINE) return;
      expect(rows.flatMap(row => countFailures(row))).toEqual([]);
      expect(churn.back).toEqual(rows[2].back);
      expect(rows[3].back.passes).toEqual(rows[1].back.passes);
      expect(rows[2].back.passes[0], 'Back capture excludes the covered 64 strips')
        .toBe(rows[0].back.passes[0]);
    }, 120000);

    test(mode + ' Back scroll bounds a declared split without retained tabs', async () => {
      const rows = [];
      for (const size of [8, 64]) rows.push(await read(size, {fixture: 'mount-split'}));
      console.log(`BACK_SPLIT ${mode} ${JSON.stringify(rows)}`);
      expect(rows.flatMap(row => countFailures(row))).toEqual([]);
      expect(rows[1].back.passes[0], 'the covered split pane adds constant capture work')
        .toBe(rows[0].back.passes[0]);
    }, 90000);

    for (const [seed, reason] of [
      ['empty', null], ['scan', 'discovery reads'], ['siblings', 'path reads'],
    ]) {
      test(mode + ' Back scroll refuses the ' + seed + ' seed', async () => {
        const row = await read(64, {seed});
        if (reason) expect(countFailures(row).some(failure => failure.includes(reason))).toBe(true);
        console.log(`BACK_SEED ${mode} ${seed} ${JSON.stringify(row)}`);
      }, 45000);
    }

    if (!process.env.EXACT_BACK_BASELINE) {
      const member = (run, mutate) => withDeliveryPage('membership/' + mode, run, mutate);
      const mount = seed => member(async ({page, call}) => {
        await call('Page.addScriptToEvaluateOnNewDocument', {source: `
          const create = Document.prototype.createElement;
          Document.prototype.createElement = function(tag, ...args) {
            const node = create.call(this, tag, ...args);
            if (tag==='form') {
              const field=create.call(this,'input');
              field.name='matches';
              node.append(field);
              globalThis.sawNamedControl=node.matches===field;
            }
            return node;
          };`});
        const {turn} = await functionEntries(page, ['turn']);
        await call('Profiler.stopPreciseCoverage');
        const {breakpointId} = await call('Debugger.setBreakpoint', {location: turn.location,
          condition: '(globalThis.formError=()=>turn.error?.message,false)'});
        await page.evaluate(`${get('previous')}.click()`);
        await call('Debugger.removeBreakpoint', {breakpointId});
        expect(await page.evaluate('sawNamedControl'), 'a real form control shadows the element method').toBe(true);
        const error = await page.evaluate('formError()');
        if (seed) expect(error).toBe('node.matches is not a function');
        else {
          expect(error).toBeUndefined();
          expect(await page.evaluate(`${get('form')} instanceof HTMLFormElement`)).toBe(true);
        }
      }, html => {
        const form = once(html, "tag:'section'", "tag:'form'");
        return seed ? once(form, 'Element.prototype.matches.call(node,scrollers)', 'node.matches(scrollers)') : form;
      });
      test(mode + ' Back scroll mounts a form with a control named matches', () => mount(false), 30000);
      test(mode + ' Back scroll refuses a clobbered mount hook', () => mount(true), 30000);
      test(mode + ' Back scroll restores auxiliary scrollers and retains covered SVG panes',
        () => member(args => membership(args, get, frames)), 30000);
      for (const [anchor, replace, message] of [
        [/,\[data-k\^=m\d+-\]/, '', 'auxiliary scroller was captured'],
        ['if(node instanceof SVGElement&&node.inert)return false;', '', 'covered SVG keeps its scroll offset'],
        ['routeScrollMounts.get(node)<=selection.mount', '!(routeScrollMounts.get(node)>selection.mount)',
          'returning tab resets an unregistered scroller'],
      ]) {
        test(mode + ' Back scroll refuses a membership change at ' + message, async () => {
          await expect(member(args => membership(args, get, frames), html => once(html, anchor, replace)))
            .rejects.toThrow(message);
        }, 30000);
      }
      test(mode + ' Back scroll drops a scroller evicted by a virtual list', () =>
        withDeliveryPage('virtual/' + mode, args => virtualRemoval(args, get, frames),
          html => once(html, 'node.remove();old.delete(key);',
            "if(node.dataset.testid==='virtual-row')globalThis.virtualEvictions=(globalThis.virtualEvictions||0)+1;node.remove();old.delete(key);")), 30000);
      test(mode + ' Back scroll selects the shared map where paths cross repeated rows', async () => {
        await read(8, {fixture: 'mount-plain', indexed: true, duplicate: true});
        await read(8, {fixture: 'mount-small', indexed: false, duplicate: true, strips: false});
        const small = [], siblings = [], wide = [];
        for (const size of [8, 64]) {
          small.push(await read(size, {fixture: 'mount-small', indexed: false, strips: false}));
          siblings.push(await read(size, {fixture: 'mount-sibling', indexed: true, strips: false}));
          wide.push(await read(size, {fixture: 'mount-split', wide: true, indexed: true}));
        }
        expect(small[1].back.comparisons).toBe(small[0].back.comparisons);
        for (const {size, back} of siblings) {
          expect(back.resolutionReads + back.comparisons).toBeLessThanOrEqual(2 * size + 64);
        }
        expect(wide.flatMap(countFailures)).toEqual([]);
        console.log(`BACK_RESOLVER ${mode} ${JSON.stringify({small, siblings, wide})}`);
      }, 120000);
    }

    if (process.env.EXACT_BACK_TIMING && mode === 'release') {
      test(mode + ' Back scroll attribution at fourfold CPU slowdown', async () => {
        const load = loadavg()[0].toFixed(2);
        console.log(`BACK_LOAD ${load}`);
        const fixtures = process.env.EXACT_BACK_SPLIT_TIMING ? ['mount', 'mount-split'] : ['mount'];
        for (const fixture of fixtures) {
          const rows = [];
          for (const size of [8, 64]) rows.push(await read(size, {counted: false, cycles: repeats, fixture}));
          console.log(`BACK_TIMING ${JSON.stringify({fixture, load, repeats, rows})}`);
        }
      }, 180000);
    }
    if (process.env.EXACT_BACK_UNWRAPPED && mode === 'release') {
      test(mode + ' Back scroll unwrapped script time at fourfold CPU slowdown', async () => {
        const load = loadavg()[0].toFixed(2);
        for (const fixture of ['mount', 'mount-split']) {
          const rows = [];
          for (const size of [8, 64]) rows.push(await read(size, {pure: true, cycles: repeats, fixture}));
          console.log(`BACK_UNWRAPPED ${JSON.stringify({fixture, load, repeats, rows})}`);
        }
        if (process.env.EXACT_BACK_FALLBACK_TIMING) {
          const fixture = 'fallback-back', rows = [];
          for (const size of [8, 64]) {
            rows.push(await withDeliveryPage(fixture + '/' + mode, args => timeFallback(args, size, get, frames)));
          }
          console.log(`BACK_UNWRAPPED ${JSON.stringify({fixture, load, repeats, rows})}`);
        }
      }, 180000);
    }
  }
}
