import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {join} from 'node:path';
import {seedChunk} from '../../route-loading/literal-browser.mjs';
import {once} from '../../support/differential.mjs';

// After the first link the continuation owns navigation. A failed import
// reloads the committed destination. Read the departing pane at pagehide
// because the document that receives the load has its own scroll state.
export async function deferredRefusal(observe, {dir, regions}, seed, earlyReset) {
  assert.ok(regions?.templates.other, 'the publication emits the deferred destination');
  const handler = "async handler(){traversing='link';try{";
  const chunk = seed && seedChunk(dir, regions.continuation, source => seed === 'failure'
    ? once(source, '}finally{traversing=false;}routeScrollRestore(false);',
      '}finally{traversing=false;routeScrollRestore(false);}')
    : once(source, handler, handler + earlyReset));
  return observe('deferred-refusal', '/', async page => {
    const reply = Promise.withResolvers(), placed = Promise.withResolvers();
    await page.exposeFunction('releaseFallback', () => placed.resolve());
    await page.route('**/other/two', async route => {
      await placed.promise;
      return route.continue();
    });
    const other = '**' + regions.templates.other;
    await page.route(other, async route => {
      await reply.promise;
      return route.fulfill({status:404});
    });
    try {
      await page.evaluate(() => scrollProbe.click('open'));
      await page.getByTestId('item').waitFor({timeout:5000});
      const transfer = page.waitForRequest(other, {timeout:5000});
      const before = await page.evaluate(async () => {
        const {click, node, set, hold, release, settle} = scrollProbe;
        await settle();
        set(600);
        node('pane').scrollTop = 320;
        const keys = navigation.entries().map(entry => entry.key);
        navigation.addEventListener('navigateerror', async () => {
          release();
          await settle();
          await window.releaseFallback();
        }, {once:true});
        addEventListener('pagehide', () => {
          sessionStorage.departure = JSON.stringify({
            view:node('item')?.textContent, offsets:[scrollY, node('pane').scrollTop],
          });
        }, {once:true});
        hold();
        click('deferred');
        return keys;
      });
      await transfer;
      const pending = await page.evaluate(() => {
        const pane = scrollProbe.node('pane');
        const offsets = [scrollY, pane.scrollTop];
        pane.dispatchEvent(new WheelEvent('wheel', {bubbles:true}));
        return {offsets, key:navigation.currentEntry.key};
      });
      const failure = page.waitForResponse(other, {timeout:5000});
      const loaded = page.waitForEvent('load', {timeout:5000});
      reply.resolve();
      assert.equal((await failure).status(), 404);
      await loaded;
      const result = await page.evaluate(() => {
        const entries = navigation.entries();
        return {
          departure:JSON.parse(sessionStorage.departure), path:location.pathname,
          type:performance.getEntriesByType('navigation')[0].type,
          keys:entries.map(entry => entry.key), saved:entries.at(-2).getState().scroll,
        };
      });
      assert.equal(result.departure.view, 'Item', 'the departing pane stays visible until fallback');
      assert.deepEqual([result.type,result.path], ['reload','/other/two']);
      assert.deepEqual(result.keys, [...before,pending.key], 'the reload keeps the committed entry');
      assert.deepEqual([result.saved.window[1],result.saved.nodes[0][2]], [600,320]);
      return {task:pending.offsets, settled:result.departure.offsets};
    } finally {
      reply.resolve();
      placed.resolve();
    }
  }, 'chromium', 'release', false, chunk);
}

export async function coldLinkPlacement(page, {dir, regions}) {
  assert.ok(regions?.templates.item, 'the first link needs a deferred template and continuation');
  const transfers = new Set();
  await page.route('**/regions/*.js', route => {
    const path = new URL(route.request().url()).pathname;
    transfers.add(path);
    return route.fulfill({path:join(dir, path), contentType:'text/javascript'});
  });
  const trace = await page.evaluate(async () => {
    const {click, node, set, hold, release, settle, placementFrames} = scrollProbe;
    const pane = node('pane'), offsets = () => [scrollY, pane.scrollTop];
    set(600);
    pane.scrollTop = 320;
    const before = offsets(), frames = placementFrames();
    const finished = new Promise((resolve, reject) => {
      const timeout = setTimeout(() => reject(Error('The deferred first link did not finish')), 5000);
      navigation.addEventListener('navigatesuccess', () => {
        clearTimeout(timeout);
        resolve(offsets());
      }, {once:true});
    });
    hold();
    click('open');
    const task = await finished;
    const path = location.pathname, screen = node('item')?.textContent;
    const beforeMount = !!node('late-pane');
    click('increment');
    const late = node('late-pane');
    late.scrollTop = 250;
    const placed = late.scrollTop;
    release();
    await settle();
    return {before, task, path, screen, beforeMount, placed, settled:[...offsets(), late.scrollTop],
      frames:placementFrames()-frames, samePane:node('pane') === pane};
  });
  assert.ok(transfers.has(regions.continuation) && transfers.has(regions.templates.item),
    'the first link installs the continuation and loads its destination');
  assert.deepEqual([trace.path,trace.screen], ['/items/one','Item']);
  assert.deepEqual(trace.before, [600,320]);
  assert.deepEqual(trace.task, [0,0], 'the first link places the window and shared pane in the task');
  assert.deepEqual([trace.beforeMount,trace.placed,trace.samePane], [false,250,true]);
  return [trace.settled, trace.frames > 0];
}

function publishUnsplit(root, fixture) {
  const name = fixture + '-full';
  const app = join(root, fixture), out = join(root, 'sites', name, 'release');
  const result = Bun.spawnSync(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test',
    'cold-entries', 'route_loading_publication', '--', '--ignored', '--exact'], {
    env:{...Bun.env, CARGO_INCREMENTAL:'0', EXACT_ROUTE_LOADING_BUILD:JSON.stringify([app, out, false, false])},
  });
  assert.equal(result.exitCode, 0, result.stdout.toString() + result.stderr.toString());
  return name;
}

function firstLink(page, link = 'open') {
  return page.evaluate(link => {
    const {key} = navigation.currentEntry;
    return new Promise((resolve, reject) => {
      const timeout = setTimeout(() => reject(Error('The first routed link did not settle')), 5000);
      const settle = result => { clearTimeout(timeout); resolve({key,...result}); };
      navigation.addEventListener('navigatesuccess', () => settle({}), {once:true});
      navigation.addEventListener('navigateerror', ({error}) => {
        settle({refusal:[error?.reason ?? error?.name, error?.detail ?? error?.message]});
      }, {once:true});
      scrollProbe.click(link);
    });
  }, link);
}

async function fragmentHandoff(page) {
  await page.evaluate(() => navigation.navigate('#stay').finished.then(() => {}));
  const step = await firstLink(page);
  if (step.refusal) return {refusal:step.refusal};
  const addresses = [], screens = [];
  const record = async id => {
    addresses.push(await page.evaluate(() => location.pathname + location.search + location.hash));
    screens.push(await page.getByTestId(id).textContent({timeout:5000}));
  };
  const recordTop = await page.evaluate(key => {
    const top = navigation.entries().find(entry => entry.key === key)?.getState()?.router?.stack.at(-1);
    return top ? [top[2],top[5]] : null;
  }, step.key);
  await record('item');
  await page.goBack({timeout:5000});
  const returned = await page.evaluate(() => navigation.currentEntry.key);
  await record('open');
  await page.goForward({timeout:5000});
  await record('item');
  return {addresses, screens, recordTop, sameKey:returned === step.key};
}

async function coldEntryJourney(page, {fragments, offset, moves}) {
  await page.evaluate(offset => { scrollProbe.node('pane').scrollTop = offset; }, offset);
  const keys = [], arrivals = [];
  async function read() {
    const {key, state, visit} = await page.evaluate(async () => {
      await scrollProbe.settle();
      const {node} = scrollProbe;
      return {
        key:navigation.currentEntry.key,
        visit:navigation.currentEntry.getState()?.router?.stack.at(-1)?.[2] ?? null,
        state:[(node('item') ?? node('open'))?.textContent,
          location.pathname+location.search+location.hash, node('pane')?.scrollTop],
      };
    });
    assert.ok(key, 'every step has a browser entry key');
    if (!keys.includes(key)) keys.push(key);
    const step = [...state, keys.indexOf(key)];
    return [...step, visit];
  }
  await read();
  for (const fragment of fragments) {
    await page.evaluate(fragment => navigation.navigate(fragment).finished.then(() => {}), fragment);
    await read();
  }
  assert.equal((await firstLink(page)).refusal, undefined, 'the first link is accepted');
  await read();
  for (const move of moves) {
    if (typeof move === 'number') {
      const browser = await page.context().newCDPSession(page);
      try {
        const {currentIndex, entries} = await browser.send('Page.getNavigationHistory');
        await browser.send('Page.navigateToHistoryEntry', {entryId:entries[currentIndex-2].id});
        await page.waitForFunction(key => navigation.currentEntry.key === key, keys[move], {timeout:5000});
      } finally {
        await browser.detach();
      }
    } else {
      await page[move === 'back' ? 'goBack' : 'goForward']({timeout:5000});
    }
    arrivals.push(await read());
  }
  return arrivals;
}

function offsetAndFocus(page) {
  return page.evaluate(async () => {
    await scrollProbe.settle();
    const entry = navigation.currentEntry;
    return [entry.key, location.pathname+location.search+location.hash,
      entry.getState()?.router?.stack.at(-1)?.[2] ?? null,
      scrollProbe.node('pane').scrollTop, document.activeElement?.dataset.testid ?? null];
  });
}

function historyWrites(page) {
  return page.evaluate(() => {
    const writes = [0,0,0];
    for (const [index, owner, name] of [
      [0,history,'replaceState'], [1,history,'pushState'], [2,navigation,'updateCurrentEntry'],
    ]) {
      const original = owner[name];
      owner[name] = function (...args) {
        if (index === 2 || args[2] != null) writes[index]++;
        return original.apply(this, args);
      };
    }
    scrollProbe.historyWrites = writes;
  });
}

async function departingOffset(page, link) {
  await historyWrites(page);
  await page.evaluate(() => {
    const {node} = scrollProbe;
    node('pane').scrollTop = 320;
    node('increment').focus({preventScroll:true});
  });
  const before = await offsetAndFocus(page);
  const entries = () => page.evaluate(() => navigation.entries().length);
  const count = await entries();
  const {key, refusal} = await firstLink(page, link);
  assert.equal(refusal, undefined, 'the first link is accepted');
  assert.equal(key, before[0]);
  assert.equal(await entries(), count + 1, 'the first link creates one entry');
  const writes = await page.evaluate(() => scrollProbe.historyWrites);
  assert.deepEqual(writes.slice(0, 2), [0,0], 'the first link makes no History API URL writes');
  const departing = await page.evaluate(key => {
    const entry = navigation.entries().find(entry => entry.key === key);
    const state = entry.getState(), top = state?.router?.stack.at(-1);
    return {
      address:entry.url.slice(location.origin.length),
      router:state?.router,
      url:top?.[2],
      row:state?.scroll?.nodes[0]?.slice(1, 3),
      sameVisit:!!top && state.scroll?.visit === top[0],
    };
  }, key);
  const destination = (await offsetAndFocus(page))[1];
  await page.goBack({timeout:5000});
  const [returnedKey, address, visit, offset, focus] = await offsetAndFocus(page);
  const screen = await page.getByTestId(link === 'open' ? 'open' : 'item').textContent({timeout:5000});
  await page.goForward({timeout:5000});
  const forward = (await offsetAndFocus(page))[1];
  return {before:before.slice(1), writes, offset, focus, address, visit, screen, sameKey:returnedKey === key,
    departing, destination, forward};
}

async function canonicalWrites(page) {
  await historyWrites(page);
  const {refusal} = await firstLink(page);
  assert.equal(refusal, undefined, 'the first link is accepted');
  assert.equal((await offsetAndFocus(page))[1], '/items/one');
  return page.evaluate(() => scrollProbe.historyWrites);
}

async function secondReturn(page, link) {
  const {key, refusal} = await firstLink(page, link);
  assert.equal(refusal, undefined, 'the first link is accepted');
  await page.goBack({timeout:5000});
  const [firstKey, address, visit] = await offsetAndFocus(page);
  await page.evaluate(() => {
    scrollProbe.node('pane').scrollTop = 320;
    scrollProbe.node('increment').focus({preventScroll:true});
  });
  await page.goForward({timeout:5000});
  const forward = await offsetAndFocus(page);
  await page.goBack({timeout:5000});
  const [secondKey, returned, recorded, offset, focus] = await offsetAndFocus(page);
  return {first:[firstKey === key,address,visit], forward:forward[1],
    second:[secondKey === key,returned,recorded,offset,focus]};
}

async function waitingLoad(page) {
  const first = await page.evaluate(async () => {
    scrollProbe.node('pane').scrollTop = 320;
    await navigation.navigate('#first').finished;
    const {key} = navigation.currentEntry;
    await navigation.navigate('#stay').finished;
    return key;
  });
  const {refusal} = await firstLink(page);
  assert.equal(refusal, undefined, 'the first link is accepted');
  await page.evaluate(() => {
    scrollProbe.click('increment');
    const style = document.createElement('style');
    style.textContent = '[data-testid="pane"]{height:1060px!important;min-height:1060px!important;max-height:1060px!important}';
    document.head.append(style);
  });
  await page.goBack({timeout:5000});
  return page.evaluate(async first => {
    const {node, settle, hold, release, placementFrames} = scrollProbe;
    await settle();
    const pane = node('pane'), late = node('late-pane');
    const older = {
      saved:navigation.currentEntry.getState()?.scroll?.nodes[0][2],
      clamped:pane.scrollTop,
    };
    late.scrollTop = 250;
    hold();
    const load = () => late.dispatchEvent(new Event('load'));
    const before = placementFrames();
    load();
    const waiting = placementFrames()-before;
    const arrival = placementFrames(), start = performance.now();
    await navigation.traverseTo(first).finished;
    const saved = !!navigation.currentEntry.getState()?.scroll;
    load();
    const frames = placementFrames()-arrival;
    release();
    await settle();
    return {older, waiting, address:location.pathname+location.hash, late:late.scrollTop, frames, saved,
      rows:document.querySelectorAll('[data-testid^="ordinary-"]').length,
      marker:node('authored-markers')?.textContent, ms:performance.now()-start};
  }, first);
}

export function coldEntryTests({test, label, observe, prepare}) {
  const fixture = 'cold-link-placement', query = '/?campaign=mail';
  let full;
  function paths() {
    const {root, publication} = prepare();
    full ??= publishUnsplit(root, fixture);
    return {full, publication};
  }
  function release(name, entry, journey, build, seed) {
    const chunk = seed && seedChunk(build.dir, seed.press ? build.regions.press : build.regions.continuation,
      seed.press ?? seed);
    return observe(name, entry, journey, 'chromium', 'release', false, chunk);
  }
  const named = (name, check) => test(label(name, 'chromium', 'release'), check, 60_000);
  const stamp = 'navigation.updateCurrentEntry({state:record});';
  const omitStamp = {press: source => once(source, stamp, '')};
  const startWithFragment = {press: source => once(source, stamp,
    'record.router.stack.at(-1)[5]=location.hash.slice(1);'+stamp)};
  const authored = source => once(source, 'arrival?.stack?.at(-1)?.[2]===raw?undefined:routeURL(raw,true)', 'undefined');
  const home = (address, pane, key) => ['Open item',address,pane,key];
  async function refuses(run, seed, reason, actual, expected) {
    await assert.rejects(() => run(seed), error => {
      if (error.code !== 'ERR_ASSERTION') throw error;
      assert.equal(error.message.split('\n', 1)[0], reason);
      assert.deepEqual(error.actual, actual);
      assert.deepEqual(error.expected, expected);
      console.info('Cold-entry seed refused:', reason);
      return true;
    });
  }

  named('cold-link-fragment', async () => {
    const {full, publication} = paths();
    const journey = (name, build, seed) => release(name, '/', fragmentHandoff, build, seed);
    const unsplit = await journey(full);
    const reason = 'the handoff records the departing visit and returns to its key';
    const expected = [['/',''],true];
    async function check(seed) {
      const deferred = await journey(fixture, publication, seed);
      assert.deepEqual(deferred.addresses, unsplit.addresses);
      assert.deepEqual(deferred.screens, unsplit.screens);
      assert.deepEqual(deferred.addresses, ['/items/one','/#stay','/items/one']);
      assert.deepEqual(deferred.screens, ['Item','Open item','Item']);
      assert.deepEqual([deferred.recordTop,deferred.sameKey], expected, reason);
    }
    await check();
    await refuses(check, omitStamp, reason, [null,true], expected);
    await refuses(check, startWithFragment, reason, [['/','stay'],true], expected);
  });

  named('cold-entry-query', async () => {
    const {full, publication} = paths();
    const dropFragment = source => once(source, "(traversing===true?location.hash:'')", "''");
    const keepRaw = source => once(source, 'routeAddress()!==url)&&url',
      'routeAddress()!==url&&traversing!==true)&&url');
    const cases = [
      {fragments:[], moves:['back','forward'], hash:'', key:0},
      {fragments:['#stay'], moves:['back','forward'], hash:'#stay', key:1},
      {fragments:['#first','#stay'], moves:[1,'forward','forward'], hash:'#first', key:1},
    ];
    for (const {fragments, moves, hash, key} of cases) {
      const scenario = {fragments, offset:0, moves};
      const journey = (name, build, seed) => release(name, query,
        page => coldEntryJourney(page, scenario), build, seed);
      const unsplit = await journey(full);
      const expected = [...home('/'+hash,0,key), '/'];
      const reason = 'Back stamps the canonical arrival at the same browser key';
      async function check(seed) {
        const deferred = await journey(fixture, publication, seed);
        assert.deepEqual(deferred[0], expected, reason);
        assert.deepEqual(deferred, unsplit);
      }
      assert.deepEqual(unsplit[0], expected);
      await check();
      if (!hash)
        await refuses(check, keepRaw, reason, [...home(query,0,key), '/'], expected);
      if (hash === '#stay')
        await refuses(check, dropFragment, reason, [...home('/',0,key), '/'], expected);
      if (hash === '#first') {
        await refuses(check, keepRaw, reason, [...home(query+hash,0,key), null], expected);
        await refuses(check, authored, reason, ['Item',query+hash,0,key,null], expected);
      }
    }
  });

  named('cold-entry-second-return', async () => {
    const {full} = paths();
    for (const [entry, canonical, link, destination] of [
      [query, '/', 'open', '/items/one'],
      ['/items/%6Fne', '/items/one', 'deferred', '/other/two'],
    ]) {
      const expected = {first:[true,canonical,canonical], forward:destination,
        second:[true,canonical,canonical,320,'increment']};
      assert.deepEqual(await release(full, entry, page => secondReturn(page, link)), expected);
      assert.deepEqual(await release(fixture, entry, page => secondReturn(page, link)), expected);
    }
  });

  const departures = [
    [query, '/', '/', 'open', 'Open item', '/items/one'],
    [query+'#stay', '/#stay', '/', 'open', 'Open item', '/items/one'],
    ['/items/%6Fne', '/items/one', '/items/one', 'deferred', 'Item', '/other/two'],
  ];
  named('cold-entry-query-departing-offset', async () => {
    const {full} = paths();
    const observed = [];
    for (const [entry, address, visit, link, screen, destination] of departures) {
      const expected = {offset:320, focus:'increment', address, visit, screen, sameKey:true,
        departing:{address:entry, url:visit, row:[0,320], sameVisit:true}, destination, forward:destination};
      const unsplit = await release(full, entry, page => departingOffset(page, link));
      expected.departing.router = unsplit.departing.router;
      assert.deepEqual(unsplit, {...expected, before:[address,visit,320,'increment'], writes:[0,0,2],
        departing:{...expected.departing,address}});
      const {before, writes, ...result} = await release(fixture, entry,
        page => departingOffset(page, link));
      assert.deepEqual(before, [entry,null,320,'increment'], 'the cold document keeps its arriving address');
      assert.deepEqual([result.destination,result.forward], [destination,destination]);
      observed.push({writes, result, expected});
    }
    for (const {writes, result, expected} of observed) {
      assert.equal(result.offset, 320, 'Back restores the departing cold query entry at 320');
      assert.deepEqual(result, expected);
      assert.deepEqual(writes, [0,0,3], 'the handoff and first link write only entry state');
    }
  });

  for (const mode of ['development','release']) {
    test(label('cold-entry-canonical-writes', 'chromium', mode), async () => {
      const writes = await observe(fixture, '/', canonicalWrites, 'chromium', mode);
      assert.deepEqual(writes, [0,0,mode === 'release' ? 3 : 2], 'canonical history writes stay at the baseline');
      console.info('Canonical first link writes:', mode, writes);
    }, 60_000);
  }

  named('cold-entry-scroll', async () => {
    const {full, publication} = paths();
    const run = (name, build, seed) => release(name, '/', waitingLoad, build, seed);
    const older = {saved:320, clamped:140};
    const expected = {older, waiting:1, address:'/#first', late:250, frames:0, saved:false};
    const requeued = {...expected, late:0, frames:2};
    const unsplitExpected = {...requeued, saved:true};
    const markerText = 'arrival?undefined:routeURL(raw,true) /*continuation{*/';
    async function trace(name, build, seed, rows) {
      const {ms, rows:shown, marker, ...result} = await run(name, build, seed);
      assert.equal(shown, rows);
      assert.equal(marker, rows ? markerText : undefined);
      console.info('Cold-entry restore work:', JSON.stringify({name, rows, seed:!!seed, ms, ...result}));
      return result;
    }
    assert.deepEqual(await trace(full, null, null, 0), unsplitExpected);
    const reason = 'a same-visit arrival without a scroll record cancels the older wait before load';
    const early = "if(restore==='same'&&!saved){routeScrollWaiting=null;return;}";
    const resetLoop = 'for(const node of reset)place(node,0,0);';
    const withoutEarly = source => once(once(source, early, ''), resetLoop,
      "if(restore!=='same'||saved)"+resetLoop);
    const {work} = prepare();
    const selections = [[0, fixture, publication], ...[8,64].map(rows => {
      const name = fixture+'-'+rows;
      return [rows, name, work.get(name)];
    })];
    for (const [rows, name, build] of selections) {
      assert.ok(build?.regions.continuation, name);
      const check = async seed => assert.deepEqual(await trace(name, build, seed, rows), expected, reason);
      await check();
      await refuses(check, withoutEarly, reason, requeued, expected);
    }
  });

  named('cold-entry-unsplit-restore', () => {
    const {root, publication} = prepare();
    full ??= publishUnsplit(root, fixture);
    const html = readFileSync(join(root, 'sites', full, 'release', 'index.html'), 'utf8');
    const restore = source => source.match(/node\?\.focus\(\{preventScroll:true\}\);(routeScrollRestore\([^;]+\);)/)?.[1];
    const expected = 'routeScrollRestore(true);';
    const selected = restore(readFileSync(join(publication.dir, publication.regions.continuation), 'utf8'));
    const reason = 'cold-link-placement-full emits the ordinary scroll restore call';
    const check = source => assert.equal(restore(source), expected, reason);
    check(html);
    assert.equal(selected, "routeScrollRestore(sameVisit?'same':true);");
    const seed = once(html, 'node?.focus({preventScroll:true});' + expected,
      'node?.focus({preventScroll:true});' + selected);
    assert.throws(() => check(seed), error => {
      assert.equal(error.code, 'ERR_ASSERTION');
      assert.equal(error.message.split('\n', 1)[0], reason);
      assert.equal(error.actual, selected);
      assert.equal(error.expected, expected);
      console.info('Cold-entry seed refused:', reason);
      return true;
    });
  });
}
