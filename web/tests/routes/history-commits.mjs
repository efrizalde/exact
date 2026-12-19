import assert from 'node:assert/strict';
import {existsSync, mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {countDoors} from '../route-loading/literal-browser.mjs';
import {attachProbe, probeAnchors, reloadClamp, serve} from './history-server.mjs';
import awaited from './history-commits-awaited.json';
import {once} from '../support/differential.mjs';
import {awaitedPopTests} from './awaited-pop.mjs';
import {requestLifecycleTests} from './request-lifecycle.mjs';
import {privacyHistoryPage, visitPrivacyTests} from './visit-privacy.mjs';
import {coldEntryTests} from './cold-entry.mjs';
import {assertStackPublication, countResetRows, mountedCases, mountedFallback, mountedFinding, mountedVisit, recoveryNames, retainedScrollAndFocus, scrollRecovery} from './scroll-recovery.mjs';
const deadline = 120_000;
const frame = page => page.evaluate('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
const click = (page, id) => page.evaluate(`void matrix.node(${JSON.stringify(id)}).click()`);
async function clickAndFrame(page, id) {
  await click(page, id);
  await frame(page);
}
const scrollActions = {frame,toolbar,click,clickAndFrame,wait};
const read = page => page.evaluate('matrix.read()');
const edit = (page, value) => page.evaluate(`matrix.edit(${JSON.stringify(value)})`);
function initialize({strip, noApi, seed, countWindow, countRetry, mode}, countResetRows) {
  const api = window.navigation;
  const intercept = NavigateEvent.prototype.intercept;
  const entries = api.entries.bind(api);
  const traverseTo = api.traverseTo.bind(api);
  const matrix = window.matrix = {
    token: crypto.randomUUID(), changes: [], navigates: [], departures: [], returns: [],
    options: [], traversalTiming: [], rejections: [], blurs: [], calls: [],
    enumerations: 0, candidates: 0, historicalReads: 0, modals: 0, errors: [],
    node(id) {
      return [...document.querySelectorAll(`[data-testid="${id}"]`)].find(node => !node.closest('[inert]'));
    },
    text(id) {
      return this.node(id)?.textContent ?? null;
    },
    read() {
      return {
        url: location.pathname, view: this.text('route'), edit: this.text('edited'),
        edits: this.text('edits'), row: this.text('retained'), blur: this.text('blurred'), focus: this.text('focused'),
        active: document.activeElement?.dataset.testid ?? null, modal: !!this.node('notice')?.open,
        window: [scrollX, scrollY], scroll: this.node('scroll')?.scrollTop ?? null,
        scrollX: this.node('scroll')?.scrollLeft ?? null,
      };
    },
    edit(value) {
      const field = this.node('draft');
      field.value = value;
      field.dispatchEvent(new InputEvent('input', {bubbles: true, data: value}));
    },
    records() {
      return {
        entries: entries().map(e => [e.id, e.getState()]),
        stored: Object.keys(sessionStorage).sort().map(key => [key, sessionStorage.getItem(key)]),
      };
    },
    fillHistory(size) {
      const state = api.currentEntry.getState();
      for (let n = entries().length; n < size; n++) {
        history.pushState(null, '', location.href);
        if (state !== undefined) api.updateCurrentEntry({state});
      }
      return entries().length;
    },
    async historyWork(button, view = 'route', {fill, pad} = {}) {
      const nativeEntries = fill ? this.fillHistory(fill) : entries().length;
      const start = performance.now(), enumerations = this.enumerations, reads = this.historicalReads;
      const candidates = this.candidates;
      const receipts = this.changes.length;
      const before = document.body.routeCheck?.frame();
      const retirementVisits = document.body.turnWork?.retirementVisits;
      this.padHistory = pad;
      try { this.node(button).click(); } finally { this.padHistory = 0; }
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      const after = document.body.routeCheck?.frame();
      return {
        ms: performance.now() - start, enumerations: this.enumerations - enumerations,
        nativeEntries, candidates: this.candidates - candidates,
        historicalReads: this.historicalReads - reads, receipts: this.changes.length - receipts,
        retirement: before && after && [document.body.turnWork.retirementVisits - retirementVisits, before.visits.length + after.visits.length],
        url: location.pathname, view: this.text(view),
      };
    },
    // Only the outside listener can delay a commit. Product options still pass through the probe below.
    intercept,
    holdBack(phase) {
      this.holdNavigation('traverse', phase);
    },
    holdNavigation(type, phase = 'precommitHandler') {
      let release;
      const open = new Promise((resolve, reject) => {
        release = failure => failure ? reject(typeof failure === 'string' ? new Error(failure) : failure) : resolve();
      });
      this.held = null;
      api.addEventListener('navigate', event => {
        if (event.navigationType !== type) return;
        this.held = {started: false, release, signal: event.signal, target: event.destination.key};
        intercept.call(event, {[phase]: () => {
          this.held.started = true;
          return open;
        }});
      }, {once: true});
    },
    installInlineReceipt() {
      api.traverseTo = key => {
        const from = api.currentEntry;
        const target = entries().find(entry=>entry.key===key);
        let state = target.getState();
        const projected = {key, id:target.id, index:target.index, url:target.url, getState:()=>state};
        this.inlineReplace = true;
        try { History.prototype.replaceState.call(history,null,'',target.url); }
        finally { this.inlineReplace = false; }
        Object.defineProperty(api,'currentEntry',{value:projected});
        api.updateCurrentEntry = update => {
          state = structuredClone(update.state);
          this.inlineStamps++;
        };
        this.inlineStamps = 0;
        this.inTraverse = true;
        try { api.dispatchEvent(new NavigationCurrentEntryChangeEvent('currententrychange',{navigationType:'traverse',from})); }
        finally { this.inTraverse = false; }
        return {committed:Promise.resolve(projected),finished:Promise.resolve(projected)};
      };
    },
  };
  if (countWindow) {
    const scrollTo = window.scrollTo;
    matrix.windowWrites = 0;
    window.scrollTo = function(...args) {
      matrix.windowWrites++;
      return scrollTo.apply(this, args);
    };
    matrix.elementWrites = [];
    const elementScroll = Element.prototype.scrollTo;
    const note = (node, key) => {
      if (node.dataset.testid?.startsWith('scroll')) matrix.elementWrites.push([node.dataset.testid, key]);
    };
    Element.prototype.scrollTo = function(...args) {
      const result = elementScroll.apply(this, args);
      note(this, [this.scrollLeft, this.scrollTop]);
      return result;
    };
    for (const key of ['scrollTop', 'scrollLeft']) {
      const property = Object.getOwnPropertyDescriptor(Element.prototype, key);
      Object.defineProperty(Element.prototype, key, {...property, set(value) {
        note(this, key);
        property.set.call(this, value);
      }});
    }
  }
  if (countWindow && (mode==='dev' || seed)) countResetRows(matrix,seed,mode==='dev');
  if (countRetry) {
    const work = matrix.retry = {attempts:0, batches:0};
    const schedule = window.requestAnimationFrame;
    window.requestAnimationFrame = function(callback) {
      if (!String(callback).includes('routeScrollEpoch')) return schedule.call(this,callback);
      return schedule.call(this,time=>{
        work.attempts++;
        callback(time);
        if (seed === 'double-retry') {
          work.attempts++;
          callback(time);
        }
      });
    };
    const Observer = window.MutationObserver;
    window.MutationObserver = class extends Observer {
      constructor(callback) {
        const tracked = String(callback).includes('routeScrollWaiting');
        super(tracked ? (...args)=>{work.batches++;callback(...args);} : callback);
      }
    };
  }
  if (seed === 'manual-window') history.scrollRestoration = 'manual';
  if (noApi) Object.defineProperty(window, 'navigation', {value: undefined});
  NavigateEvent.prototype.intercept = function(options) {
    matrix.options.push([this.navigationType, Object.hasOwn(options, 'precommitHandler')]);
    const {precommitHandler, ...compatible} = options;
    if (strip && precommitHandler) throw new Error('precommitHandler must not be passed');
    return intercept.call(this, compatible);
  };
  api.entries = function() {
    matrix.enumerations++;
    const result = entries();
    // Chromium trims its retained history after a traversal. The larger reading adds
    // nonmatching candidates to the real entries while keeping the same browser action.
    if (matrix.padHistory > result.length) result.unshift(...Array(matrix.padHistory-result.length).fill(result[0]));
    result.findLast = match => Array.prototype.findLast.call(result, entry => {
      matrix.candidates++;
      return match(entry);
    });
    return result;
  };
  const getState = NavigationHistoryEntry.prototype.getState;
  NavigationHistoryEntry.prototype.getState = function() {
    if (this.id !== api.currentEntry.id) matrix.historicalReads++;
    return getState.call(this);
  };
  api.traverseTo = function(key, options) {
    let result;
    matrix.inTraverse = true;
    try { result = traverseTo(key, options); }
    finally { matrix.inTraverse = false; }
    result.committed.catch(error => matrix.rejections.push(['committed', error.message]));
    result.finished.catch(error => matrix.rejections.push(['finished', error.message]));
    return result;
  };
  for (const method of ['pushState', 'replaceState']) {
    const native = history[method];
    history[method] = function(...args) {
      matrix.calls.push([method, args[2], matrix.text('route'), matrix.modals]);
      if (matrix.breakHistory === method) {
        matrix.breakHistory = null;
        throw new DOMException('history write rejected', 'SecurityError');
      }
      return native.apply(this, args);
    };
  }
  const showModal = HTMLDialogElement.prototype.showModal;
  HTMLDialogElement.prototype.showModal = function() {
    matrix.modals++;
    return showModal.call(this);
  };
  api.addEventListener('navigate', event => {
    matrix.navigates.push([event.navigationType, event.cancelable, new URL(event.destination.url).pathname]);
    if (seed === 'history-scan' && event.navigationType === 'push') api.entries()[0].getState();
  });
  api.addEventListener('currententrychange', event => {
    if (!event.navigationType) return;
    if (matrix.swallowReceipt&&event.navigationType==='traverse') event.stopImmediatePropagation();
    if (seed === 'extra-window-write' && event.navigationType === 'traverse') scrollTo(scrollX, scrollY);
    if (matrix.inlineReplace) {
      event.stopImmediatePropagation();
      return;
    }
    matrix.changes.push([event.navigationType, location.pathname, event.from.id, api.currentEntry.id]);
    if (event.navigationType === 'traverse') matrix.traversalTiming.push(['receipt', !!matrix.inTraverse]);
  });
  window.addEventListener('blur', event => {
    if (event.target.dataset?.testid?.endsWith('-blur')) {
      matrix.blurs.push(matrix.text('route'));
    }
  }, true);
  if (seed === 'drop-held-input') {
    window.addEventListener('input', event=>event.stopImmediatePropagation(), true);
  }
  window.addEventListener('pagehide', event => {
    matrix.departures.push(event.persisted);
  });
  window.addEventListener('pageshow', event => {
    matrix.returns.push(event.persisted);
  });
  window.addEventListener('error', event => matrix.errors.push(event.message));
  window.addEventListener('unhandledrejection', event => matrix.errors.push(String(event.reason)));
}

function assertFrame(label, actual, expected) {
  assert.deepEqual(Object.fromEntries(Object.keys(expected).map(key => [key, actual[key]])), expected, label);
}

function assertHistoryWork(work, path, mode) {
  assertFrame('measured input confirms URL and view once', work, {url:path, view:path, receipts:1});
  assert.equal(work.retirement !== undefined, mode === 'dev', 'only development reports retirement work');
  if (work.retirement) {
    const [examined, visits] = work.retirement;
    assert.ok(examined > 0 && examined <= visits, 'retirement examines at most the prior and next visits');
  }
}

async function wait(page, condition, ms = 1_000) {
  const start = performance.now();
  do {
    if (await page.evaluate(condition)) return true;
    await Bun.sleep(12);
  } while (performance.now() - start < ms);
  return false;
}
async function settle(page, condition = "location.pathname==='/'", label = condition) {
  assert.equal(await wait(page, condition), true, label);
  await frame(page);
}
async function toolbar(page, delta) {
  if(page.travel){await page.travel(delta);await frame(page);return;}
  const {currentIndex, entries} = await page.call('Page.getNavigationHistory');
  const destination = entries[currentIndex + delta];
  assert.ok(destination, 'toolbar destination exists');
  await page.call('Page.navigateToHistoryEntry', {entryId: destination.id});
  await settle(page, `location.pathname===${JSON.stringify(new URL(destination.url).pathname)}`);
}

async function pressLink(page, id) {
  const point = await page.evaluate(`(() => {
    const box = matrix.node(${JSON.stringify(id)}).getBoundingClientRect();
    return {x:box.x+box.width/2, y:box.y+box.height/2};
  })()`);
  for (const type of ['mousePressed', 'mouseReleased']) {
    await page.call('Input.dispatchMouseEvent', {type, ...point, button: 'left', clickCount: 1});
  }
}

async function openDetail(page) {
  await click(page, 'push');
  assertFrame('detail setup accepts its push', await read(page), {url:'/detail', view:'/detail'});
}

async function removeListAndReturn(page, view) {
  assert.ok(await page.evaluate("!!matrix.node('optional-list')"), 'the overlay contains its list');
  await edit(page, 'remove');
  await toolbar(page, -1);
  assert.ok(await page.evaluate("!matrix.node('optional-list')"), 'the closed overlay lost its list');
  assertFrame('Back restores the visible list', await read(page), {url:'/', view, scroll:320});
  await page.evaluate("void Object.assign(matrix.node('scroll'),{scrollTop:480,title:'Updated'})");
  await frame(page);
  assert.equal((await read(page)).scroll,480,'a removed overlay list at the origin leaves no pending restore');
}

const value = page => page.evaluate("matrix.text('value')");
const increment = (page, count) => page.evaluate(`for(let i=0;i<${count};i++)matrix.node('increment').click()`);

async function forwardScalar(page, mode, size = 2) {
  const nativeSize = Math.min(size, 8);
  assert.equal(await page.evaluate(`matrix.fillHistory(${nativeSize-1})`), nativeSize-1, 'direct entry starts at the required history size');
  await click(page, 'next');
  await click(page, 'root');
  assert.equal((await read(page)).url, '/', 'first root action replaces the detail entry');
  await increment(page, 7);
  assert.equal(await value(page), '7', 'the root visit has seven edits');
  await toolbar(page, -1);
  assert.equal((await read(page)).url, '/items/a', 'Back returns to the direct entry');
  const history = await page.evaluate(`({count:navigation.entries().length,index:navigation.currentEntry.index,
    roots:navigation.entries().filter(e=>new URL(e.url).pathname==='/').map(e=>e.index)})`);
  assert.deepEqual(history, {count:nativeSize,index:nativeSize-2,roots:[nativeSize-1]}, 'the only root entry is forward');
  const work = await page.evaluate(`matrix.historyWork('root','route',{pad:${size}})`);
  assertHistoryWork(work, '/', mode);
  assert.equal(await value(page), '7', 'pop leaves the root value live');
  assert.equal(work.enumerations, 1, 'scalar pop enumerates history once');
  assert.equal(work.candidates, size, 'scalar pop examines each possible backward entry once');
  assert.equal(work.historicalReads, 0, 'scalar pop reads no entry when no earlier URL matches');
  await toolbar(page, 1);
  assert.equal(await value(page), '7', 'browser Forward leaves the root value live');
  return work;
}

const rowsAre = (size, count) => Array.from({length:size}, (_, index) => `${index}:${count}`);
const rows = page => page.evaluate(`[...document.querySelectorAll('[data-testid=retained]')].map(node=>node.textContent)`);

const checks = {
  async 'scroll-marker'({page}) {
    const marker = await page.evaluate(`fetch(location.href).then(r=>r.text()).then(html=>
      new DOMParser().parseFromString(html,'text/html').querySelector('[data-testid=scroll-marker]').textContent)`);
    assert.equal(marker,'if(!published||traversing||publishing)return;const focus= /*restore-scroll*/');
    assert.equal(await page.evaluate("matrix.text('scroll-marker')"),marker,'activation preserves the authored marker');
    await click(page,'rows');
    assert.equal(await page.evaluate("matrix.node('scroll').innerText"),'Short pane extent','the page with the marker processes input');
  },
  async 'scalar-forward'({page, mode}) {
    await forwardScalar(page, mode);
  },

  async 'scalar-marker'({page}) {
    const cold = await page.evaluate(`fetch(location.href).then(r=>r.text()).then(html=>
      new DOMParser().parseFromString(html,'text/html').querySelector('[data-testid="marker"]').textContent)`);
    assert.equal(cold, 'routeCommit();', 'the cold publication shows the authored marker');
    assert.equal(await page.evaluate("matrix.text('marker')"), cold, 'activation preserves the authored marker');
    await click(page, 'increment');
    assert.equal(await page.evaluate("matrix.text('value')"), '1', 'the published page activates');
  },
  async 'scalar-duplicate-reload'({page}) {
    await click(page, 'next');
    await increment(page, 2);
    const prior = await page.evaluate('navigation.currentEntry.key');
    await click(page, 'third');
    await increment(page, 3);
    const middle = await page.evaluate('navigation.currentEntry.key');
    await click(page, 'next');
    await increment(page, 1);
    assert.notEqual(await page.evaluate('navigation.currentEntry.key'), prior, 'each visit has its own browser entry');
    await page.reload();
    await frame(page);
    assert.equal(await value(page), '0', 'reload initializes the root value');
    await click(page, 'to-c');
    assert.ok(await wait(page, `navigation.currentEntry.key===${JSON.stringify(middle)}`), 'reload adopts the browser entry stack');
    assert.equal(await value(page), '0', 'pop leaves the initialized root value');
    await click(page, 'to-b');
    assert.ok(await wait(page, `navigation.currentEntry.key===${JSON.stringify(prior)}`), 'pop selects the older visit with the same URL');
    assert.equal(await value(page), '0', 'the older duplicate shares the initialized root value');
    await toolbar(page, 1);
    assert.equal(await value(page), '0', 'the middle visit shares the initialized root value');
    await toolbar(page, 1);
    assert.equal(await value(page), '0', 'the newer duplicate shares the initialized root value');
  },
  async 'cold-popover-back'({page}) {
    await page.evaluate("matrix.node('scroll').scrollTop=320");
    await pressLink(page, 'detail');
    await settle(page, "matrix.text('route')==='Detail'");
    await removeListAndReturn(page, 'List');
  },

  async 'toolbar-back-twice'({page, config}) {
    await page.evaluate("void Object.assign(matrix.node('scroll'),{ariaHidden:'true',scrollTop:320})");
    await openDetail(page);
    await frame(page);
    await page.evaluate("matrix.node('disabled-scroll').scrollTop=210");
    const pair = config.strip ? [90,0] : [0,80];
    await page.evaluate("matrix.node('notice').show()");
    await page.evaluate(`matrix.node('optional-list').scrollTo(${pair})`);
    await clickAndFrame(page, 'alternate');
    assertFrame('second toolbar setup accepts its push', await read(page), {url:'/alternate', view:'/alternate'});
    await toolbar(page, -1);
    assertFrame('first Back returns to detail', await read(page), {url:'/detail', view:'/detail'});
    assert.equal(await page.evaluate("matrix.node('disabled-scroll').disabled"), true);
    assert.equal(await page.evaluate("matrix.node('disabled-scroll').scrollTop"), 210, 'first Back restores a disabled button');
    assert.deepEqual(await page.evaluate("['scrollLeft','scrollTop'].map(k=>matrix.node('optional-list')[k])"), pair, 'Back restores the scrolled dialog list');
    await page.evaluate("matrix.node('notice').close()");
    await removeListAndReturn(page, '/');
    const saved = await page.evaluate('navigation.currentEntry.getState().scroll.nodes.map(row=>row[2])');
    assert.deepEqual(saved,[0,320],'the ordinary scroller at the origin keeps its record');
    assert.deepEqual(await page.evaluate("matrix.navigates.findLast(([type])=>type==='traverse')"), ['traverse', false, '/'], 'second toolbar traversal is non-cancelable');
  },

  async 'back-and-input'({page, open}) {
    await openDetail(page);
    await page.evaluate("matrix.holdBack(); matrix.node('back').click(); matrix.edit('same task')");
    await wait(page, 'matrix.held?.started');
    const waiting = await read(page);
    const held = await page.evaluate('!!matrix.held?.started');
    await page.evaluate('matrix.held?.release()');
    await settle(page);
    const live = await read(page);
    assertFrame('same-task input accepts while Back waits', waiting, {row:'0:1', edit:'same task', edits:'1', view:'/'});
    assert.equal(held, true, 'same-task input runs with a held browser operation');
    assertFrame('same-task input cannot discard Back', live, {url:'/', view:'/', row:'0:1', edit:'same task', edits:'1'});
    await open(async cold => {
      assertFrame('cold publication starts at the same URL', await read(cold), {url:'/', view:'/', row:'0:0', edit:'', edits:'0'});
      await click(cold, 'bump');
      await edit(cold, 'same task');
      assertFrame('live Back and independent input agree with a cold replay', await read(cold),
        {url:live.url, view:live.view, row:live.row, edit:live.edit, edits:live.edits});
    });
  },

  async 'retained-back-write'({open, mode}) {
    const observations = [];
    for (const size of [24, 192]) {
      await open(async page => {
        await openDetail(page);
        assert.deepEqual(await rows(page), rowsAre(size, 0), 'fixture mounts every retained row');
        const start = performance.now();
        await page.evaluate("matrix.first=matrix.node('retained'); matrix.holdBack(); matrix.baseline=document.body.turnWork?.turns; matrix.node('back').click()");
        await wait(page, 'matrix.held?.started');
        const pending = await rows(page);
        await page.evaluate('matrix.held?.release()');
        await settle(page);
        const confirmed = await rows(page);
        const metrics = await page.evaluate(`({
          retained:matrix.first===matrix.node('retained'),
          turns:document.body.turnWork?.turns-matrix.baseline,
          receipts:matrix.changes.filter(row=>row[0]==='traverse').length
        })`);
        console.info('HISTORY_BACK_WORK', JSON.stringify({mode, size, ms:performance.now()-start,
          updatedBeforeReceipt:pending.filter((row,i)=>row===`${i}:1`).length, ...metrics}));
        observations.push({size, pending, confirmed, metrics});

      }, {fixture:size===24?'ready':'many'});
    }
    for (const {size, pending, confirmed, metrics} of observations) {
      assert.equal(pending.filter((row, i)=>row===`${i}:1`).length, size, 'Back updates every retained row before confirmation');
      assert.deepEqual(confirmed, rowsAre(size, 1), 'Back writes each retained row once');
      assert.equal(metrics.receipts, 1, 'authored Back confirms once');
      assert.equal(metrics.retained, true, 'Back preserves the retained row');
      if (Number.isFinite(metrics.turns)) assert.equal(metrics.turns, 1, 'Back uses one turn through confirmation');
    }
  },

  async 'throwing-blur'({page}) {
    await page.evaluate("matrix.node('refuse-blur').focus(); matrix.node('push').click()");
    await frame(page);
    assertFrame('throwing blur refuses only itself', await read(page), {url:'/detail', view:'/detail', blur:'0'});
    assert.deepEqual(await page.evaluate('matrix.blurs'), ['/detail'], 'throwing blur starts after publication');
  },

  async 'dialog-focus'({page}) {
    await clickAndFrame(page, 'reveal');
    assertFrame('real modal focus has an independent write', await read(page), {modal:true, focus:'1', active:'dialog-field'});
    assert.equal(await page.evaluate('matrix.modals'), 1, 'one modal effect releases');
  },
  async 'arrival-heading'({page}) {
    await clickAndFrame(page, 'alternate');
    assertFrame('the destination header receives focus', await read(page),
      {url:'/alternate', view:'/alternate', active:'heading'});
    assert.equal(await page.evaluate('document.activeElement.tabIndex'),-1,'the heading stays out of Tab order');
    await clickAndFrame(page, 'push-effect');
    assertFrame('a dialog opened by navigation owns focus', await read(page),
      {url:'/detail', view:'/detail', modal:true, active:'dialog-field'});
  },

  'retained-scroll-and-focus': ({page}) => retainedScrollAndFocus(page,scrollActions),

  async 'reload-live-offsets'({page}) {
    await page.evaluate("scrollTo(90,330); matrix.node('scroll').scrollTo(70,240); matrix.node('draft').focus({preventScroll:true})");
    await frame(page);
    assertFrame('live offsets reach both targets before reload', await read(page), {window:[90,330], scrollX:70, scroll:240, active:'draft'});
    await page.reload();
    await frame(page);
    assertFrame('reload restores live document and element offsets', await read(page), {window:[90,330], scrollX:70, scroll:240, active:null});
  },

  async 'older-entry-newer-visit'({page}) {
    const set = value => page.evaluate(`matrix.node('scroll').scrollTop=${value}`);
    const olderKey = await page.evaluate('navigation.currentEntry.key');
    await set(100);
    await click(page, 'other');
    await clickAndFrame(page, 'list');
    const initial = (await read(page)).scroll;
    await set(500);
    await click(page, 'other');
    await page.evaluate(`navigation.traverseTo(${JSON.stringify(olderKey)}).finished.catch(()=>{})`);
    await frame(page);
    await openDetail(page);
    await click(page, 'back');
    await settle(page);
    const older = await read(page);
    await click(page, 'other');
    await clickAndFrame(page, 'list');
    assert.deepEqual([initial, older.url, older.view, older.scroll, (await read(page)).scroll],
      [100, '/', '/', 100, 500], 'entry restore and visit carry retain independent offsets');
  },

  async 'listener-rejections'({page}) {
    await openDetail(page);
    await page.evaluate("matrix.navTarget=navigation.entries().find(e=>e.index===navigation.currentEntry.index-1).key");
    const before = await page.evaluate('matrix.records()');
    await page.evaluate(`matrix.node('draft').focus({preventScroll:true}); matrix.node('scroll').scrollTop=210;
      matrix.holdBack(); void navigation.traverseTo(matrix.navTarget)`);
    assert.equal(await wait(page, 'matrix.held?.started'), true, 'real precommit listener holds the staged operation');
    await page.evaluate("matrix.held.release('external precommit rejection')");
    await settle(page, "matrix.rejections.some(row=>row[1]==='external precommit rejection')");
    const refused = await page.evaluate('matrix.records()');
    const refusedUrl = (await read(page)).url;
    await page.evaluate("matrix.holdBack('handler'); void navigation.traverseTo(matrix.navTarget)");
    assert.equal(await wait(page, 'matrix.held?.started'), true, 'real postcommit listener runs');
    const confirmed = await page.evaluate('({entry:navigation.currentEntry.id, records:matrix.records()})');
    await page.evaluate("matrix.held.release('external postcommit rejection')");
    await settle(page, "matrix.rejections.some(row=>row[1]==='external postcommit rejection')");
    assert.equal(refusedUrl, '/detail', 'precommit rejection leaves the source entry current');
    assert.deepEqual(refused.entries.map(([id,state],i)=>[id,JSON.stringify(state)===JSON.stringify(before.entries[i]?.[1])]),
      before.entries.map(([id])=>[id,true]), 'precommit rejection writes no entry stamps');
    assert.deepEqual(refused.stored,before.stored, 'precommit rejection writes no storage snapshots');
    assert.deepEqual(await page.evaluate('({entry:navigation.currentEntry.id, records:matrix.records()})'),
      confirmed, 'postcommit rejection keeps confirmed history records');
    assertFrame('postcommit rejection keeps the accepted screen', await read(page), {url:'/', view:'/', row:'0:0'});
  },

  async 'authored-back-receipt'({page, mode, config}) {
    await openDetail(page);
    await click(page, 'back');
    await settle(page);
    console.info('HISTORY_RECEIPT_TIMING', JSON.stringify({mode,strip:!!config.strip,
      events:await page.evaluate('matrix.traversalTiming')}));
    assertFrame('authored Back commits URL view and write', await read(page), {url:'/', view:'/', row:'0:1'});
    assert.equal(await page.evaluate("matrix.changes.filter(row=>row[0]==='traverse').length"), 1,
      'authored Back has one browser receipt');
  },

  async 'in-call-receipt'({page}) {
    await openDetail(page);
    await page.evaluate(`matrix.installInlineReceipt();
      matrix.startTurns=document.body.turnWork?.turns;
      matrix.node('back').click()`);
    await frame(page);
    assert.deepEqual(await page.evaluate('matrix.traversalTiming'), [['receipt',true]],
      'the substituted traversal delivers its receipt inside the call');
    assertFrame('an in-call receipt confirms without replaying the app turn', await read(page),
      {url:'/',view:'/',row:'0:1'});
    const {stamps, turnCount, stampedRoute} = await page.evaluate(`({
      stamps:matrix.inlineStamps, turnCount:document.body.turnWork?.turns-matrix.startTurns,
      stampedRoute:navigation.currentEntry.getState()?.router?.stack.at(-1)?.[2]
    })`);
    assert.deepEqual([stamps,stampedRoute], [1,'/'], 'the in-call receipt stamps the destination exactly once');
    if (Number.isFinite(turnCount)) assert.equal(turnCount,1,'the in-call receipt starts no app turn');
  },

  async 'window-reload'({page}) {
    await page.evaluate('scrollTo(0,330)');
    await frame(page);
    const before = await page.evaluate('({mode:history.scrollRestoration, y:scrollY})');
    await page.reload();
    await frame(page);
    assert.deepEqual([before, await page.evaluate('({mode:history.scrollRestoration, y:scrollY})')],
      [{mode:'auto',y:330},{mode:'auto',y:330}], 'declared element scroller leaves document reload to Chromium');
  },

  async 'cold-window-restoration'({open}) {
    const extent = "({view:matrix.text('route'), extent:matrix.text('extent'), height:document.documentElement.scrollHeight, width:document.documentElement.scrollWidth})";
    const cold = await open(page=>page.evaluate(extent), {path:'/other'});
    assert.equal(cold.extent, 'Other content', 'the cold destination publishes its full extent');
    const readings = [];
    for (const scenario of ['restore','horizontal','user-scroll','depart']) {
      await open(async (page, origin, server) => {
        assert.deepEqual(await page.evaluate(extent),cold,'the older entry starts as the cold publication');
        const horizontal = scenario === 'horizontal';
        const saved = horizontal ? [900,0] : [0,900];
        assert.deepEqual(await page.evaluate(`scrollTo(...${JSON.stringify(saved)});[scrollX,scrollY]`),
          saved,'the older entry starts at the intended offset');
        await page.evaluate("navigation.navigate('/detail',{history:'push'}).finished.then(()=>{})");
        await frame(page);
        assertFrame('the short detail cannot retain the older window offset', await read(page),
          {url:'/detail',view:'Detail',window:[0,0]});

        assert.equal(await page.evaluate("matrix.evictRegion('other')"),true,'the older region becomes cold');
        server.hold = true;
        if (scenario === 'depart') {
          const records = await page.evaluate('matrix.records()');
          await page.evaluate("matrix.holdBack(); void navigation.traverseTo(navigation.entries()[navigation.currentEntry.index-1].key)");
          assert.equal(await wait(page,'matrix.held?.started'),true,'the browser holds the unconfirmed cold traversal');
          await page.evaluate("matrix.held.release('cold traversal refused')");
          assert.equal(await wait(page,"matrix.rejections.some(row=>row[1]==='cold traversal refused')"),true,
            'the browser refuses the cold traversal');
          assertFrame('the refused traversal keeps the source screen',await read(page),{url:'/detail',view:'Detail',window:[0,0]});
          assert.deepEqual(await page.evaluate('matrix.records()'),records,'the refused traversal keeps the entry records');
          assert.deepEqual(server.requests,[],'the refused traversal starts no destination load');
        }
        await toolbar(page,-1);
        assert.equal((await read(page)).url, '/other', 'the browser confirms the cold destination');
        for (let i=0; i<100 && !server.requests.length; i++) await Bun.sleep(10);
        assert.ok(server.requests.includes(server.destination),
          'cold traversal loads the destination region after confirmation');
        assert.equal(await page.evaluate("!!matrix.node('extent')"), false,
          'the destination extent is absent while its region is held');
        assert.deepEqual((await read(page)).window,[0,0],'the window cannot yet reach the saved offset');
        if (scenario === 'depart') {
          const resource = JSON.stringify(origin+server.destination);
          const earlier = await page.evaluate(`performance.getEntriesByName(${resource}).length`);
          await toolbar(page,1);
          server.release();
          await settle(page, `performance.getEntriesByName(${resource}).length>${earlier}`,
            'the abandoned destination download still finishes');
          assertFrame('a released region cannot restore over the newer entry',await read(page),{url:'/detail',view:'Detail',window:[0,0]});
          return;
        }
        const userScroll = scenario === 'user-scroll';
        let expected = saved;
        if (userScroll) {
          // Give the loading document a smaller scroll range for real user input.
          await page.evaluate("document.documentElement.style.minHeight='1200px'");
          await page.call('Input.dispatchMouseEvent',{type:'mouseWheel',x:180,y:300,deltaX:0,deltaY:180});
          await settle(page, 'scrollY>0 && scrollY<900', 'the user scrolls before the region mounts');
          expected = await page.evaluate('[scrollX,scrollY]');
        } else {
          const limited = horizontal ? 'width:600px!important' : 'height:1px!important;min-height:0!important';
          await page.evaluate(`matrix.shortExtent=document.head.appendChild(document.createElement('style'));
            matrix.shortExtent.textContent='[data-testid=extent]{${limited}}'`);
        }
        server.release();
        await settle(page, "matrix.text('extent')==='Other content'", 'the released region mounts');
        if (!userScroll) {
          assert.deepEqual(await page.evaluate('[scrollX,scrollY]'),[0,0],
            'an insufficient mounted extent does not consume the held offset');
          await page.evaluate('matrix.shortExtent.remove()');
          await frame(page);
        }
        assert.deepEqual(await page.evaluate(extent),cold,'the mounted region matches its cold publication');
        readings.push({userScroll, expected, actual:await page.evaluate('[scrollX,scrollY]')});
        if (scenario === 'restore') {
          await page.evaluate("scrollTo(0,500); matrix.node('extent').style.height='2800px'");
          await frame(page);
          assert.equal(await page.evaluate('scrollY'),500,'a later content batch does not reapply the offset');
        }
      }, {path:'/other', evict:true});
    }
    for (const {userScroll, expected, actual} of readings) {
      assert.deepEqual(actual,expected,userScroll
        ? 'late content preserves the newer user scroll'
        : 'late content restores the confirmed window offset once it can reach it');
    }
  },

  async 'frozen-return'({page, origin}) {
    await page.evaluate("matrix.node('draft').focus({preventScroll:true}); scrollTo(100,350); matrix.node('scroll').scrollTo(80,225)");
    await frame(page);
    const before = await read(page);
    const token = await page.evaluate('matrix.token');
    await page.navigate(origin+'/__outside');
    await toolbar(page, -1);
    await wait(page, 'matrix.returns.includes(true)');
    const returned = await page.evaluate('({token:matrix.token, hidden:matrix.departures, shown:matrix.returns})');
    if (returned.token !== token || returned.shown.at(-1) !== true) {
      const status = await page.call('Page.getNavigationHistory');
      throw Error(`Chromium did not return a frozen document: ${JSON.stringify({returned, index:status.currentIndex})}`);
    }
    assert.deepEqual(returned.hidden, [true], 'the original document really froze');
    assertFrame('persisted return leaves frozen focus and offsets intact', await read(page),
      {active:before.active, window:before.window, scrollX:before.scrollX, scroll:before.scroll});
  },

  async 'held-release-chunk'({open, mode}) {
    const readings = [];
    for (const cold of [true, false]) {
      await open(async (page, origin, server) => {
        if (!cold) {
          await pressLink(page, 'detail');
          assert.equal(await wait(page, "matrix.text('route')==='Detail'"), true, 'first region activates the live session');
        }
        if (mode === 'dev') {
          await page.evaluate(`navigation.addEventListener('navigate',event => {
            event.intercept({handler:() => fetch('/__hold', {signal:event.signal})});
          }, {once:true})`);
        }
        server.hold = true;
        await pressLink(page, cold ? 'detail' : 'other');
        for (let i=0; i<100 && !server.requests.length; i++) await Bun.sleep(10);
        assert.ok(server.requests.length > 0, 'region or development handler requested held bytes');
        await page.evaluate("matrix.node('draft').focus({preventScroll:true})");
        await page.call('Input.insertText',{text:'typed during fetch'});
        const edited = (await read(page)).edit;
        server.release();
        await settle(page, `matrix.text('route')===${cold ? "'Detail'" : "'Other'"}`);
        readings.push({cold, edited, ...(await read(page))});
      });
    }
    assert.deepEqual(readings.map(({cold,edited,url,view,edit})=>[cold,edited,url,view,edit]), [
      [true,'typed during fetch','/detail','Detail','typed during fetch'],
      [false,'typed during fetch','/other','Other','typed during fetch'],
    ], 'real input and each held chunk both accept');
  },

  async 'blur-navigates'({page}) {
    await page.evaluate("matrix.calls=[]; matrix.node('navigate-blur').focus(); matrix.node('push').click()");
    await frame(page);
    assertFrame('blur navigation supplies the final route', await read(page), {url:'/other', view:'/other', blur:'1'});
    assert.deepEqual(await page.evaluate('matrix.calls'), [['pushState','/other','/other',0]],
      'blur navigation causes exactly one browser operation after publication');
    assert.deepEqual(await page.evaluate('matrix.blurs'), ['/detail'], 'navigating blur starts after publication');
  },

  async 'supersession'({open, mode}) {
    const readings = [];
    for (const size of [8, 64]) {
      const push = await open(async page => {
        await openDetail(page);
        await click(page, 'alternate');
        await page.evaluate(`matrix.keys=Object.fromEntries(navigation.entries().map(e=>[new URL(e.url).pathname,e.key]))`);
        const move = path => page.evaluate(`navigation.traverseTo(matrix.keys[${JSON.stringify(path)}]).finished.catch(()=>{})`);
        const start = performance.now();
        const samples = [];
        for (let i=0; i<size; i++) {
          await move('/detail');
          await page.evaluate(`matrix.node('scroll').scrollTop=${100+i}; matrix.holdBack(); void navigation.traverseTo(matrix.keys['/'])`);
          const held = await wait(page, 'matrix.held?.started', 200);
          await move('/alternate');
          samples.push(await page.evaluate(`(() => {
            const attempt=matrix.held;
            attempt?.release();
            return {held:${held}, aborted:!!attempt?.signal.aborted, route:location.pathname};
          })()`));
        }
        const native = samples.filter(s=>s.held&&s.aborted&&s.route==='/alternate').length;
        console.info('HISTORY_SUPERSESSION', JSON.stringify({mode, size, ms:performance.now()-start, native}));
        assert.equal(native, size, 'each real held traversal loses to its newer navigation');
        return page.evaluate(`matrix.historyWork('push','route',{fill:${size}})`);
      });
      const tab = await open(page => page.evaluate(`matrix.historyWork('other','route',{fill:${size}})`));
      console.info('HISTORY_SUPERSESSION_WORK', JSON.stringify({mode, size, push, tab}));
      assert.deepEqual([push.nativeEntries,tab.nativeEntries],[size,size], 'both actions start with the required browser entries');
      for (const [work, path] of [[push, '/detail'], [tab, '/other']]) assertHistoryWork(work, path, mode);
      readings.push({push, tab});
    }
    for (const {push, tab} of readings) {
      assert.deepEqual([push.enumerations, tab.enumerations, push.historicalReads, tab.historicalReads],
        [0, 0, 0, 0], 'push and tab change enumerate no history');
    }
    for (const size of [8, 64]) {
      for (const [fixture, button, view, path] of [
        ['window', 'push', 'route', '/detail'],
        ['window', 'other', 'route', '/other'],
        ['scalar', 'next', 'url', '/items/b'],
      ]) {
        const work = await open(async page => {
          return page.evaluate(`matrix.historyWork('${button}','${view}',{fill:${size}})`);
        }, {fixture});
        console.info('HISTORY_SELECTION_WORK', JSON.stringify({mode, size, fixture, button, work}));
        assert.equal(work.nativeEntries, size, 'alternate selection starts with the required browser entries');
        assertHistoryWork(work, path, mode);
        assert.deepEqual([work.enumerations, work.historicalReads], [0, 0], 'alternate route selections enumerate no history');
      }
      const pop = await open(page => forwardScalar(page, mode, size), {fixture:'scalar-pop', path:'/items/a'});
      console.info('HISTORY_SCALAR_POP_WORK', JSON.stringify({mode, size, pop}));
    }
    for (const [size, abort] of [[8, false], [64, true]]) await open(async page => {
      assert.equal(await page.evaluate(`matrix.fillHistory(${size-1})`), size-1, 'Back starts with the required browser entries');
      await openDetail(page);
      const before = await page.evaluate("document.body.turnWork?.retirementVisits");
      await page.evaluate("matrix.enumerations=matrix.historicalReads=0;matrix.holdBack();matrix.node('back').click()");
      assert.ok(await wait(page, 'matrix.held?.started'), 'authored Back waits before confirmation');
      assert.deepEqual(await page.evaluate('[matrix.enumerations,matrix.historicalReads]'), [1,1],
        'Back enumerates once and reads the matching candidate once');
      assertFrame('held Back publishes the accepted view', await read(page), {url:'/detail', view:'/'});
      if (mode === 'dev') {
        assert.deepEqual(await page.evaluate('document.body.routeCheck.frame().removed'), [], 'held Back retires no visit');
      }
      if (abort) {
        await page.evaluate("matrix.held.release('history retirement trial')");
        assert.ok(await wait(page, "matrix.rejections.some(r=>r[0]==='committed')"), 'browser refuses the held Back');
      } else {
        await page.evaluate('matrix.held.release()');
        assert.ok(await wait(page, "location.pathname==='/'"), 'browser confirms the held Back');
      }
      await frame(page);
      assertFrame('receipt or refusal settles the accepted Back', await read(page), {url:'/', view:'/'});
      if (mode === 'dev') {
        assert.equal(await page.evaluate(`document.body.turnWork.retirementVisits-${before}`),
          5, 'settlement checks the two prior visits on this tab and the other tab, then both roots');
      }
    });
  },

  async 'input-during-held-back'({page}) {
    await openDetail(page);
    await page.evaluate("matrix.holdBack();matrix.node('back').click()");
    assert.ok(await wait(page, 'matrix.held?.started'), 'native Back stays unconfirmed while input arrives');
    const entry = '({key:navigation.currentEntry.key,router:navigation.currentEntry.getState().router})';
    const before = await page.evaluate(entry);
    assertFrame('held Back is staged on the source entry', await read(page), {url:'/detail', view:'/'});
    await edit(page, 'independent input');
    assert.equal((await read(page)).edit, 'independent input', 'the input produces its visible edit');
    const after = await page.evaluate(entry);
    await page.evaluate("matrix.held.release('held Back input trial')");
    assert.ok(await wait(page, "matrix.rejections.some(([phase])=>phase==='committed')"), 'the held Back aborts');
    assert.equal(after.key, before.key, 'input did not confirm navigation');
    assert.deepEqual(after.router, before.router, 'ordinary input preserves the router on an unconfirmed entry');
  },

  async 'synchronous-history-failure'({open}) {
    const readings = [];
    for (const [method, button, source] of [['pushState','push-effect','/'], ['replaceState','replace','/detail']]) {
      await open(async page => {
        if (method === 'replaceState') await openDetail(page);
        const before = await page.evaluate('matrix.records()');
        await page.evaluate(`matrix.breakHistory=${JSON.stringify(method)}; matrix.node(${JSON.stringify(button)}).click()`);
        await frame(page);
        const {url,view,modal,focus} = await read(page);
        const modals = await page.evaluate('matrix.modals');
        const records = await page.evaluate('matrix.records()');
        readings.push({method,source,url,view,modal,focus,modals,unchanged:JSON.stringify(records)===JSON.stringify(before)});
      });
      await open(async page => {
        if (method === 'replaceState') await openDetail(page);
        await page.evaluate('matrix.calls.length=0');
        await clickAndFrame(page, button);
        const actual = await page.evaluate('({calls:matrix.calls, modals:matrix.modals})');
        const path = method === 'replaceState' ? '/alternate' : '/detail';
        assert.deepEqual(actual,{calls:[[method,path,path,0]],modals:1},
          'the real successful browser call returns before its effect releases');
      });
    }
    assert.deepEqual(readings, ['pushState','replaceState'].map((method,index)=>{
      const source=index?'/detail':'/';
      return {method,source,url:source,view:source,modal:false,focus:'0',modals:0,unchanged:true};
    }), 'synchronous push and replace failures reconcile without effects or records');
  },

  async 'asynchronous-refusal'({page, mode}) {
    await openDetail(page);
    const source = await page.evaluate('navigation.currentEntry.key');
    const start = performance.now();
    await page.evaluate("matrix.holdBack(); matrix.startTurns=document.body.turnWork?.turns; matrix.node('back-effect').click(); matrix.edit('independent')");
    assert.equal(await wait(page, 'matrix.held?.started'), true, 'browser actually holds the traversal');
    const waiting = await read(page);
    await page.evaluate("matrix.held.release('latest traversal refused')");
    await settle(page, "matrix.rejections.some(row=>row[0]==='committed')");
    const terminal = await read(page);
    const metrics = await page.evaluate(`({turns:document.body.turnWork?.turns-matrix.startTurns,
      modals:matrix.modals, receipts:matrix.changes.filter(row=>row[0]==='traverse').length,
      rejection:matrix.rejections.find(row=>row[0]==='committed')?.[1]})`);
    console.info('HISTORY_REFUSAL_WORK', JSON.stringify({mode, ms:performance.now()-start,...metrics}));
    assert.equal(metrics.rejection, 'latest traversal refused', 'the latest committed promise really rejects');
    assert.equal(await page.evaluate('navigation.currentEntry.key'), source, 'terminal refusal rewrites the source in place');
    assertFrame('terminal refusal keeps the accepted route, writes and effects', terminal,
      {url:'/', view:'/', row:'0:1', edit:'independent', edits:'1', modal:true, focus:'1'});
    assertFrame('traversal effects release at acceptance before the refusal', waiting, {view:'/', modal:true, focus:'1'});
    assert.equal(metrics.modals, 1, 'terminal refusal does not repeat released effects');
    assert.equal(metrics.receipts, 0, 'terminal refusal has no successful traversal receipt');
    if (Number.isFinite(metrics.turns)) assert.ok(metrics.turns<=4, 'terminal failure uses at most one reconciliation turn');
  },

  async 'cold-link-and-traversal'({page}) {
    const token = await page.evaluate('matrix.token');
    assertFrame('cold link starts with source HTML', await read(page), {url:'/', view:'List'});
    await pressLink(page, 'detail');
    await wait(page, "matrix.text('route')==='Detail'");
    const detail = await read(page);
    await toolbar(page, -1);
    assert.deepEqual([detail.url, detail.view, (await read(page)).url, (await read(page)).view,
      await page.evaluate('matrix.token')], ['/detail','Detail','/','List',token],
    'cold link and following traversal work without precommit');
  },

  async 'no-precommit-options'({open}) {
    const collected = [];
    await open(async page => {
      await openDetail(page);
      await click(page,'back');
      await wait(page, "location.pathname==='/'");
      collected.push(...await page.evaluate('matrix.options'));
    });
    await open(async page => {
      await pressLink(page,'detail');
      await wait(page, "matrix.text('route')==='Detail'");
      await pressLink(page,'other');
      await wait(page, "matrix.text('route')==='Other'");
      collected.push(...await page.evaluate('matrix.options'));
    }, {fixture:'split'});
    assert.deepEqual(collected.filter(([, precommit])=>precommit), [], 'product never passes the precommit option');
  },

  async 'no-navigation-api'({page}) {
    const initial = await page.evaluate('matrix.token');
    const initialErrors = await page.evaluate('matrix.errors');
    await pressLink(page, 'detail');
    await wait(page, "location.pathname==='/detail' && matrix.text('route')==='Detail'");
    assertFrame('links load a new document without the Navigation API', await read(page), {url:'/detail', view:'Detail'});
    assert.notEqual(await page.evaluate('matrix.token'), initial, 'fallback link is a document navigation');
    assert.deepEqual([initialErrors,await page.evaluate('matrix.errors')], [[],[]],
      'fallback installs no router that needs the Navigation API');
  },
};

// Each shape makes a real repeat visit. Content changes use the fixture's own actions.
function* restoreVariants() {
  for (const mode of ['dev', 'release']) for (const split of [false, true]) {
    if (split && mode === 'dev') continue;
    for (const panes of [0, 1, 2]) for (const target of panes ? ['window', 'element'] : ['window']) {
      for (const late of panes ? ['ready', 'rows', 'pane'] : ['ready', 'rows']) {
        if (late === 'pane' && target === 'window') continue;
        for (const freeze of [false, true]) {
          yield {mode, split, panes, target, late, freeze};
        }
      }
    }
    yield {mode, split, panes:2, target:'element', late:'rows', freeze:false, move:true};
  }
}

function clampContent(late) {
  return late === 'pane' ? '[data-testid^=scroll]{display:none!important}' :
    '[data-testid=extent-row]{display:none!important}' +
    '[data-testid=pane-extent]{height:450px!important;min-height:450px!important}';
}

async function reloadRestore(open, {panes,target,late}) {
  const ids = ['scroll','scroll-2'].slice(0,panes);
  const goal = target === 'window' ? [900,...ids.map(()=>0)] : [0,...ids.map((_,i)=>500+175*i)];
  const position = page=>page.evaluate(`[scrollY,...${JSON.stringify(ids)}.map(id=>matrix.node(id)?.scrollTop??null)]`);
  return open(async (page, _origin, server) => {
    await page.evaluate(`(() => {
      const [windowY,...paneY]=${JSON.stringify(goal)};
      scrollTo(0,windowY);
      ${JSON.stringify(ids)}.forEach((id,i)=>matrix.node(id).scrollTop=paneY[i]);
    })()`);
    await frame(page);
    assert.deepEqual(await position(page),goal,'reload starts from the sampled position');
    server.clamp=clampContent(late);
    await page.reload();
    const beforeSupply = await position(page);
    assert.notDeepEqual(beforeSupply,goal,'the reloaded extent cannot yet reach its sampled position');
    await page.evaluate(`new Promise(resolve=>requestAnimationFrame(()=>{
      document.querySelector('#late-reload-content').remove();
      resolve();
    }))`);
    await frame(page);
    const actual = await position(page);
    const writes = await page.evaluate('({window:matrix.windowWrites,panes:matrix.elementWrites})');
    console.info('HISTORY_LATE_RELOAD',JSON.stringify({panes,target,late,beforeSupply,actual,goal,writes}));
    assert.deepEqual(actual,goal,'the reloaded page settles its late offsets');
    assert.deepEqual(await page.evaluate('matrix.errors'),[],'late reload reports no browser errors');
    assert.equal(writes.window,target === 'window' ? 1 : 0,'late reload writes only its held window');
    assert.deepEqual(writes.panes,target === 'window' ? [] : ids.map((id,i)=>[id,[0,goal[i+1]]]),
      'late reload writes each held pane once');
  },{fixture:`restore-0-${panes}-24`,countWindow:true});
}

async function repeatRestore(open, {mode, split, panes, target, late, freeze, move, size=24, seed,
  countRetry=false}) {
  const fixture = `restore-${+split}-${panes}-${size}`;
  const ids = panes === 2 ? ['scroll', 'scroll-2'] : panes === 1 ? ['scroll'] : [];
  const position = page => page.evaluate(`[scrollY,...${JSON.stringify(ids)}.map(id=>matrix.node(id)?.scrollTop??null)]`);
  const extents = page => page.evaluate(`[document.querySelectorAll('[data-testid=extent-row]').length,
    ...${JSON.stringify(ids)}.map(id=>matrix.node(id)?.scrollHeight??null)]`);
  const writes = page => page.evaluate('({window:matrix.windowWrites,elements:matrix.elementWrites})');
  return open(async (page, origin, server) => {
    const initial = await position(page), cold = await extents(page);
    assert.equal(cold[0],size,'the cold publication renders every generated row');
    assert.deepEqual(initial, [0,...ids.map(()=>0)], 'cold publication starts at the top');
    const token = await page.evaluate('matrix.token');
    await page.evaluate("navigation.navigate('/other',{history:'push'}).finished.then(()=>{})");
    await settle(page, "matrix.text('route')==='/other'", 'first live destination publishes');
    const goal = target === 'window' ? [900,...ids.map(()=>0)] : [0,...ids.map((_, i)=>500+i*175)];
    const positions = goal.slice(1);
    await page.evaluate(`scrollTo(0,${goal[0]}); ${JSON.stringify(ids)}.forEach((id,i)=>matrix.node(id).scrollTop=${JSON.stringify(positions)}[i]);`);
    await frame(page);
    assert.deepEqual(await position(page),goal,'the sampled entry reaches the intended offset');
    await page.evaluate("navigation.navigate('/detail',{history:'push'}).finished.then(()=>{})");
    assert.equal(await wait(page, "matrix.text('route')==='/detail'"), true, 'short destination publishes');
    if (late !== 'ready') {
      if (split) {
        const rules = clampContent(late);
        await page.evaluate(`matrix.clamp=document.head.appendChild(document.createElement('style'));
          matrix.clamp.textContent=${JSON.stringify(rules)};
          matrix.supply=()=>matrix.clamp.remove();
          if(${late === 'pane'})matrix.detachPanes=()=>{
            const saved=${JSON.stringify(ids)}.map(id=>{
              const pane=matrix.node(id),anchor=document.createComment(id);
              pane.replaceWith(anchor);
              return [pane,anchor];
            });
            matrix.supply=()=>{
              for(const [pane,anchor] of saved)anchor.replaceWith(pane);
              matrix.clamp.remove();
            };
          };`);
      } else {
        await click(page, late);
        await page.evaluate(`matrix.supply=()=>matrix.node(${JSON.stringify(late)}).click();void 0`);
      }
    }
    await frame(page);
    if (countRetry) await page.evaluate("Object.assign(matrix.retry,{attempts:0,batches:0})");
    await page.evaluate(`matrix.windowWrites=0;matrix.elementWrites=[];
      navigation.addEventListener('currententrychange',function receive(event) {
        if(event.navigationType!=='traverse')return;
        navigation.removeEventListener('currententrychange',receive);
        matrix.receipt=performance.now();
        requestAnimationFrame(()=>{
          matrix.detachPanes?.();
          if(${late !== 'ready' && !freeze && !move})requestAnimationFrame(matrix.supply);
        });
      });`);
    if (seed === 'drop-window') await page.evaluate('window.scrollTo=()=>{}');
    if (seed === 'drop-element') await page.evaluate('Element.prototype.scrollTo=()=>{}');
    server.hold=true;
    await toolbar(page,-1);
    const published = await wait(page, "matrix.text('route')==='/other'");
    if (!published) console.info('HISTORY_REPEAT_PUBLICATION',JSON.stringify({mode,split,panes,target,late,freeze,
      frame:await read(page), errors:await page.evaluate('matrix.errors'), requests:server.requests}));
    assert.equal(published, true, 'cached traversal publishes the destination');
    assert.deepEqual(server.requests, [], 'the repeat traversal makes no template request');
    let frozen;
    if (freeze) {
      const before = await position(page), beforeWrites = await writes(page);
      await page.navigate(origin+'/__outside');
      await toolbar(page,-1);
      assert.equal(await wait(page,`matrix.token===${JSON.stringify(token)}&&matrix.returns.includes(true)`),true,'the same document resumes from cache');
      frozen = {before, beforeWrites, returned:await position(page), returnWrites:await writes(page)};
      if (late !== 'ready') await page.evaluate('matrix.supply()');
    }
    if (move) {
      const point = await page.evaluate(`(() => {const b=matrix.node('scroll').getBoundingClientRect();return {x:b.x+20,y:b.y+20}})()`);
      const before = (await position(page))[1];
      await page.call('Input.dispatchMouseEvent',{type:'mouseWheel',...point,deltaX:0,deltaY:before > 0 ? -120 : 120});
      assert.equal(await wait(page,`matrix.node('scroll').scrollTop!==${before}`),true,'the user moves just the first pane');
      goal[1]=(await position(page))[1];
      await frame(page);
      await page.evaluate('matrix.supply()');
    }
    await frame(page);
    const actual = await position(page);
    const counts = await writes(page);
    const ms = await page.evaluate('performance.now()-matrix.receipt');
    const observed = {mode,split,panes,target,late,freeze,move,size,actual,expected:goal,counts,ms,frozen};
    console.info('HISTORY_LATE_WORK',JSON.stringify(observed));
    assert.deepEqual(actual,goal,'repeat restore settles every owned offset');
    assert.deepEqual(await extents(page),cold,'the settled repeat matches cold row and pane extents');
    assert.deepEqual(await page.evaluate('matrix.errors'),[],'repeat restore reports no browser errors');
    if (countRetry) {
      const work = await page.evaluate('matrix.retry');
      console.info('HISTORY_RETRY_WORK',JSON.stringify({...observed,...work,seed}));
      if (panes) {
        assert.ok(work.attempts>=1,'selected restoration makes a real attempt');
        assert.ok(work.attempts<=work.batches+1,'retry uses at most one attempt per batch after confirmation');
      } else {
        assert.deepEqual(work,{attempts:0,batches:0},'a page without scrollers runs no restoration');
      }
      assert.ok(counts.window<=work.attempts,'each attempt writes the window at most once');
      if (target==='element') assert.equal(counts.window,0,'an unchanged window incurs no writes during pane retries');
      return;
    }
    if (frozen) {
      assert.deepEqual(frozen.returned,frozen.before,'persisted return sends no position before new content');
      assert.deepEqual(frozen.returnWrites,frozen.beforeWrites,'persisted return sends no scroll writes');
    }
    const expectedWindow = target === 'window' && late !== 'ready' ? 1 : 0;
    assert.equal(counts.window,expectedWindow,'repeat restore writes the window only for a late held offset');
    // A 450px row in the 150px pane reaches 300px while its remaining rows are absent.
    const clamped = target === 'element' && late === 'rows' ? ids.map(id=>[id,[0,300]]) : [];
    const restored = target === 'element' ? ids.map((id,i)=>[id,[0,goal[i+1]]]).slice(move?1:0) : [];
    assert.deepEqual(counts.elements,[...clamped,...restored],'repeat restore writes each reachable pair once');
  }, {fixture,cache:freeze,countWindow:true,countRetry,seed});
}

const specs = [
  ['cold-popover-back', {fixture:'split-popover'}],
  ['toolbar-back-twice', {fixture:'closed'}],
  ['back-and-input'],
  ['retained-back-write'],
  ['throwing-blur'],
  ['dialog-focus'],
  ['arrival-heading'],
  ['retained-scroll-and-focus', {fixture:'mounted-ready', countWindow:true}],
  ['reload-live-offsets'],
  ['older-entry-newer-visit'],
  ['listener-rejections'],
  ['authored-back-receipt'],
  ['in-call-receipt'],
  ['window-reload'],
  ['cold-window-restoration', {fixture:'split-scroll', releaseOnly:true}],
  ['frozen-return', {cache:true}],
  ['held-release-chunk', {fixture:'split'}],
  ['blur-navigates'],
  ['supersession'],
  ['scalar-forward', {fixture:'scalar-pop', path:'/items/a'}],
  ['scalar-duplicate-reload', {fixture:'scalar-pop'}],
  ['scalar-marker', {fixture:'scalar-marker'}],
  ['input-during-held-back'],
  ['synchronous-history-failure'],
  ['asynchronous-refusal'],
  ['cold-link-and-traversal', {fixture:'split', strip:true}],
  ['no-precommit-options'],
  ['no-navigation-api', {fixture:'split', noApi:true}],
];

const compatible = new Set(['toolbar-back-twice', 'back-and-input', 'retained-back-write',
  'older-entry-newer-visit', 'listener-rejections', 'authored-back-receipt', 'asynchronous-refusal', 'supersession']);

async function windowTrial(tab, {delay, seed = false}) {
  const html = `<!doctype html><title>Window restoration trial</title><main></main><script>
    const main=document.querySelector('main');
    const render=height=>{const next=document.createElement('section'); next.style.height=height+'px'; main.replaceChildren(next)};
    render(3200);
    window.trial={views:[], move(){
      scrollTo(0,900);
      history.pushState(null,'','/detail');
      render(100);
    }};
    navigation.addEventListener('currententrychange',e=>{
      if(e.navigationType!=='traverse')return;
      trial.views.push({url:location.pathname, y:scrollY, height:document.documentElement.scrollHeight});
      if(!${delay}) render(3200);
      else trial.ready=()=>render(3200);
    });
  </script>`;
  const server=Bun.serve({hostname:'127.0.0.1',port:0,fetch:()=>new Response(html,{headers:{'content-type':'text/html'}})});
  const page=await tab({viewport:true});
  try {
    await page.navigate(server.url.href);
    assert.equal(await page.evaluate('history.scrollRestoration'),'auto','trial uses browser restoration');
    await page.evaluate('trial.move()');
    await frame(page);
    assert.equal(await page.evaluate('scrollY'),0,'short detail cannot retain the list offset');
    await toolbar(page,-1);
    const before=await page.evaluate('({y:scrollY,height:document.documentElement.scrollHeight,views:trial.views})');
    if (delay) await page.evaluate('trial.ready()');
    if (seed) await page.evaluate('scrollTo(0,0)');
    await frame(page);
    const after=await page.evaluate('({y:scrollY,height:document.documentElement.scrollHeight})');
    assert.equal(before.views.length,1,'trial sees a real same-document receipt');
    return {before,after};
  } finally {
    await page.close();
    server.stop(true);
  }
}

function restoredWindow(result) {
  assert.equal(result.after.y,900,'browser restores the saved window offset after content replacement');
}

function assertOutcome(key, failure, reason) {
  if (reason==null) {
    if (failure) throw failure;
    return;
  }
  assert.ok(failure, key+' passed and must leave the awaited list');
  assert.equal(failure.code,'ERR_ASSERTION', key+' must reach its behavioural assertion');
  assert.equal(failure.message.split('\n',1)[0],reason,key+' fails for its recorded assertion');
}
export function historyCommitTests({test, tab, afterAll}) {
  let directory, ready;
  afterAll(() => {
    if (directory) rmSync(directory,{recursive:true,force:true});
  });
  async function publications() {
    if (process.env.EXACT_HISTORY_COMMIT_CASES) return process.env.EXACT_HISTORY_COMMIT_CASES;
    return ready ??= (async () => {
      directory = mkdtempSync(join(tmpdir(),'exact-history-commits-'));
      const child = Bun.spawn(['cargo','test','-q','-p','exact-web-routes-check','publish_history_commit_matrix','--','--ignored'],{
        env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_HISTORY_COMMIT_CASES:directory},stdout:'inherit',stderr:'inherit',
      });
      assert.equal(await child.exited, 0, 'matrix publications build');
      return directory;
    })();
  }
  async function run(name, mode, options = {}) {
    const root = await publications();
    const open = async (check, overrides={}) => {
      const config = {...options,...overrides,mode};
      const site = join(config.root ?? root,mode,config.fixture??'ready');
      assert.ok(existsSync(join(site,'index.html')), `missing ${mode} publication for ${name}`);
      const server = serve(site, config);
      const init = config.init ? `(${config.init})();` : '';
      const source = `${init}(${initialize})(${JSON.stringify(config)},${countResetRows});(${countDoors})();`;
      const page = config.engine ? await privacyHistoryPage(config.engine,source) : await tab({cache:config.cache,viewport:true});
      try {
        if (!config.engine) await page.call('Page.addScriptToEvaluateOnNewDocument',{source});
        await page.navigate(server.origin+(config.path??'/'));
        if (server.state.press && !config.noApi) {
          assert.ok(await wait(page, 'self.doors > 0'), 'the press module installs its navigation listener');
        }
        await frame(page);
        return await check(page,server.origin,server.state);
      } finally {
        await page.close();
        server.stop();
      }
    };
    if (typeof name === 'function') return open((page, origin, server) => name({page, origin, frame, toolbar, wait, server, site: base => join(base,mode,options.fixture), root, mode}));
    if (name === 'reload-restore') return reloadRestore(open,options.variant);
    if (name === 'repeat-restore') return repeatRestore(open,options.variant);
    if (name === 'mounted-visit') return open(page=>mountedVisit(page, {...options,mode}, scrollActions));
    if (name === 'mounted-fallback') {
      const {leg,fixture}=options;
      if (['recreated','link','reselect-abort'].includes(leg)) return open(page=>mountedFallback(page,leg,scrollActions));
      await open(page=>mountedFinding(page,leg,scrollActions));
      if (leg==='stack-only-publication') assertStackPublication(join(root,mode,fixture),mode);
      return;
    }
    if (recoveryNames.includes(name)) return scrollRecovery(open,name,scrollActions);
    if (['retained-back-write','held-release-chunk','supersession','synchronous-history-failure',
      'no-precommit-options','cold-window-restoration'].includes(name)) {
      await checks[name]({open,mode});
    } else {
      await open((page,origin,server)=>checks[name]({page,origin,server,open,mode,config:options}));
    }
  }

  const keys = new Set();
  function record(name, mode, options, key) {
    keys.add(key);
    test('history commits '+key,async () => {
      let failure;
      try { await run(name,mode,options); } catch (error) { failure=error; }
      const assertion = failure?.message.split('\n',1)[0];
      console.info('HISTORY_MATRIX',JSON.stringify({key,status:failure?'fail':'pass',
        assertion, actual:failure?.actual, expected:failure?.expected}));
      assertOutcome(key, failure, awaited[key]);
    },deadline);
  }
  coldEntryTests(test, run, deadline);
  visitPrivacyTests(test, run, record, attachProbe, deadline);
  mountedCases(test, run, record, deadline);
  for (const mode of ['dev','release']) {
    function check(name, observe, {refusal, ...options} = {}) {
      test('history commits '+name+'/'+mode, () => {
        const read = () => run(context=>observe(context.page,context),mode,options);
        if (!refusal) return read();
        return assert.rejects(read, error=>error.code==='ERR_ASSERTION' && error.message.split('\n',1)[0]===refusal);
      }, deadline);
    }
    function mutation(anchor, change, refusal, fixture) {
      return {fixture, refusal, seed:html=>once(html,anchor,change)};
    }
    requestLifecycleTests(check,mutation);
    awaitedPopTests(test,run,mode,{click,toolbar,wait,check,mutation},deadline);
    test(`history commits authored scroll marker/${mode}`,()=>run('scroll-marker',mode,{fixture:'scroll-recovery'}),deadline);
    for (const name of recoveryNames) {
      test(`history commits scroll recovery/${mode}/${name}`,()=>run(name,mode),deadline);
    }
    for (const [name, options] of specs) {
      if (options?.releaseOnly && mode!=='release') continue;
      const key = `${name}/${mode}`;
      record(name, mode, options, key);
      if (compatible.has(name)) {
        record(name, mode, {...options,strip:true}, key+'/compatible');
      }
    }
  }
  for (const mode of ['dev','release']) for (const panes of [1,2]) {
    for (const [target,late] of [['window','rows'],['element','rows'],['element','pane']]) {
      const key = `late reload/${mode}/${panes}/${target}/${late}`;
      record('reload-restore',mode,{variant:{panes,target,late}},key);
    }
  }
  test('history commits late reload probe refuses missing and duplicate heads',()=>{
    assert.match(reloadClamp('</head>','x'),/late-reload-content/);
    for (const html of ['', '</head></head>']) assert.throws(()=>reloadClamp(html,'x'),/exactly one head boundary/);
  });
  for (const variant of restoreVariants()) {
    const {mode,split,panes,target,late,freeze,move} = variant;
    const layout = `${mode}/${split ? 'split' : 'single'}/${panes}/${target}`;
    const key = `repeat/${layout}/${late}/${move ? 'move' : freeze ? 'freeze' : 'live'}`;
    record('repeat-restore',mode,{variant},key);
    if (freeze || move || late !== (panes ? 'rows' : 'ready')) continue;
    for (const size of [24,192]) {
      test(`history commits retry law/${layout}/${size}`,
        ()=>run('repeat-restore',mode,{variant:{...variant,size,countRetry:true}}),deadline);
    }
  }
  for (const mode of ['dev','release']) {
    const variant={mode,split:false,panes:1,target:'element',late:'rows',countRetry:true};
    for (const [seed,label] of [
      ['double-retry','retry uses at most one attempt per batch after confirmation'],
      ['drop-element','repeat restore settles every owned offset'],
      ['drop-window','repeat restore settles every owned offset'],
    ]) {
      test(`history commits retry seed ${seed}/${mode}`,async()=>{
        await assert.rejects(()=>run('repeat-restore',mode,
          {variant:{...variant,seed,target:seed==='drop-window'?'window':'element'}}),
          error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]===label);
        console.info('HISTORY_SEED',JSON.stringify({seed,mode,assertion:label}));
      },deadline);
    }
  }
  test('history commits rule 7 window trial', async () => {
    const ready = await windowTrial(tab,{delay:false});
    const late = await windowTrial(tab,{delay:true});
    console.info('HISTORY_WINDOW_TRIAL',JSON.stringify({ready,late}));
    restoredWindow(ready);
    assert.throws(()=>restoredWindow(late),error=>error.code==='ERR_ASSERTION'&&error.actual===0&&error.expected===900);
  },deadline);
  test('history commits rule 7 forced window reset seed',async()=>{
    const seeded=await windowTrial(tab,{delay:false,seed:true});
    assert.throws(()=>restoredWindow(seeded),error=>error.code==='ERR_ASSERTION'&&error.actual===0&&error.expected===900);
  },deadline);
  async function windowWork(mode, size, scrollers, seed) {
    const root = await publications();
    const fixture = scrollers ? (size===24?'ready':'many') : (size===24?'window':'window-many');
    const server = serve(join(root,mode,fixture));
    const page = await tab({cache:true,viewport:true});
    try {
      await page.call('Page.addScriptToEvaluateOnNewDocument',{source:`(${initialize})(${JSON.stringify({countWindow:true,seed,mode})},${countResetRows})`});
      await page.navigate(server.origin+'/');
      await frame(page);
      assert.equal((await rows(page)).length,size,'the window work fixture mounts its retained rows');
      const count = () => page.evaluate('matrix.windowWrites');
      const restoration = await page.evaluate('history.scrollRestoration');
      const results = {};
      async function measure(kind, action, url, position, reload=false) {
        const before = reload ? 0 : await count();
        const start = performance.now();
        await action();
        await frame(page);
        const actual = await read(page);
        results[kind] = {pair:actual.window,writes:await count()-before,ms:performance.now()-start};
        console.info('HISTORY_WINDOW_WORK',JSON.stringify({mode,rows:size,scrollers,restoration,kind,seed,...results[kind]}));
        assertFrame(kind+' settles its window and view',actual,{window:position,url,view:url});
      }
      const a = [90,330], b = [56,367];
      await page.evaluate(`scrollTo(...${JSON.stringify(a)})`);
      await measure('push',()=>openDetail(page),'/detail',[0,0]);
      await page.evaluate(`scrollTo(...${JSON.stringify(a)})`);
      await measure('back-already-positioned',()=>toolbar(page,-1),'/',a);
      await page.evaluate(`scrollTo(...${JSON.stringify(b)})`);
      await measure('forward',()=>toolbar(page,1),'/detail',a);
      await measure('reload',()=>page.reload(),'/detail',a,true);
      const token = await page.evaluate('matrix.token');
      await measure('persisted-return',async()=>{
        await page.navigate(server.origin+'/__outside');
        await toolbar(page,-1);
        assert.equal(await wait(page,`matrix.token===${JSON.stringify(token)}&&matrix.returns.includes(true)`),true,
          'window work returns to the frozen document');
      },'/detail',a);
      const manual = Number(restoration==='manual');
      const bounds = {push:1,'back-already-positioned':0,forward:manual,reload:manual,'persisted-return':0};
      for (const [kind, result] of Object.entries(results)) {
        assert.ok(result.writes<=bounds[kind],`${kind} bounds window writes`);
      }
    } finally {
      await page.close();
      server.stop();
    }
  }
  for (const mode of ['dev','release']) {
    for (const size of [24,192]) for (const scrollers of [true,false]) {
      test(`history commits window write law/${mode}/${size}/${Number(scrollers)}`,
        ()=>windowWork(mode,size,scrollers),deadline);
    }
    test(`history commits window write law refuses an extra traversal write/${mode}`,async()=>{
      await assert.rejects(()=>windowWork(mode,24,true,'extra-window-write'),error=>
        error.code==='ERR_ASSERTION'&&error.message==='back-already-positioned bounds window writes');
    },deadline);
  }
  const seeds = [
    ['held-release-chunk','drop-held-input','real input and each held chunk both accept',['dev','release']],
    ['window-reload','manual-window','declared element scroller leaves document reload to Chromium',['dev','release']],
    ['supersession','history-scan','push and tab change enumerate no history',['dev','release']],
    ['supersession','eager-retirement','held Back retires no visit',['dev']],
    ['supersession','retirement-overwork','retirement examines at most the prior and next visits',['dev']],
    ['scalar-forward','forward-read','scalar pop reads no entry when no earlier URL matches',['dev','release']],
    ['scalar-forward','pop-rescan','scalar pop enumerates history once',['dev','release']],
    ['retained-scroll-and-focus','scroll-on-focus','landing focus does not scroll to the offscreen heading',['dev','release']],
  ];
  for (const [name, seed, label, modes] of seeds) for (const mode of modes) {
    const options = specs.find(([candidate])=>name===candidate)[1];
    test(`history commits seed ${seed}/${mode}`,async()=>{
      await assert.rejects(()=>run(name,mode,{...options,seed}),
        error=>error.code==='ERR_ASSERTION'&&error.message.split('\n',1)[0]===label);
      console.info('HISTORY_SEED',JSON.stringify({seed,mode,assertion:label}));
    },deadline);
  }
  test('history commits awaited rows name known checks',() => {
    for (const [key, reason] of Object.entries(awaited)) {
      assert.ok(keys.has(key), key+' is a matrix leg');
      assert.ok(reason===null || typeof reason==='string' && reason.length>0, key+' names its assertion or passes');
    }
  });
  test('history commits ledger rejects missing, stale and wrong assertions',() => {
    const key = 'seeded leg';
    const failure = new assert.AssertionError({message:'behavioural failure'});
    assertOutcome(key, undefined, undefined);
    assertOutcome(key, failure, 'behavioural failure');
    assert.throws(()=>assertOutcome(key, failure, undefined), error=>error===failure);
    assert.throws(()=>assertOutcome(key, undefined, 'behavioural failure'), /passed and must leave/);
    assert.throws(()=>assertOutcome(key, failure, 'different failure'), /recorded assertion/);
    assert.throws(()=>assertOutcome(key, Error('behavioural failure'), 'behavioural failure'), /behavioural assertion/);
  });
  test('history commits browser probes refuse missing and duplicate anchors',() => {
    for (const anchor of probeAnchors) {
      assert.equal(attachProbe(anchor,anchor,'seed'),anchor+'seed');
      for (const source of ['',anchor.repeat(2)]) {
        assert.throws(()=>attachProbe(source,anchor,'seed',false,'history seed'),
          {message:`history seed needs exactly one anchor ${JSON.stringify(anchor)}, found ${source ? 2 : 0}`});
      }
    }
  });
}
