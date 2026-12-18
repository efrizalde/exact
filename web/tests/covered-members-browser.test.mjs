import { afterAll, beforeAll, describe, expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { cdpBrowser } from '../../tools/browser/launch.mjs';
import { documentFor } from './routes-publication.mjs';
import { fixtureReady } from './support/browser.mjs';

function once(source, from, to) {
  if (source.split(from).length !== 2) throw Error('Expected one covered-member probe anchor: ' + from);
  return source.replace(from, to);
}

function instrument(source, eager, detail, perVisit) {
  const flat = source.includes(scopeCovered);
  if (eager === 'full-version') {
    source = once(source, 'const inputs=version(site,key,true);if(',
      'const inputs=version(site,key);if(');
  } else if (eager === 'no-members') {
    source = once(source, scopeCovered, scopeCovered + 'return old;');
  } else if (eager) {
    const check = 'if(shapeSameInputs(inputs,old.memberInputs.slice(old.memberInputs.length-inputs.length))){cacheMembership(old,inputs);return old;}';
    source = once(source, check, '');
  }
  const visit = flat ? 'JSON.stringify(key(v,site))' : 'JSON.stringify(key(v))';
  source = once(source, visit, '(covered&&coveredVisits++,' + visit + ')');
  if (detail) {
    const emit = "return emit(v,id+':'+ordinal";
    source = once(source, emit, "if(covered&&id==='-1')coveredDetail++;" + emit);
  }
  const read = flat ? 'members(site,key)' : 'members()';
  const collect = 'const next=' + read + ',live=';
  const start = perVisit ? 'const start=coveredVisits;' : '';
  const key = flat ? "key" : "identity.slice(identity.indexOf('|')+1)";
  const record = perVisit ? `memberWalks.push([JSON.parse(${key}).at(-1)[1].split(':',1)[0],coveredVisits-start]);` : '';
  return once(source, collect,
    'const next=(()=>{' + start + 'covered=true;try{return ' + read + '}finally{covered=false;' + record + '}})(),live=');
}

const frames = 'new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))';
const modes = ['dev', 'release'];
const sizes = [8, 512];
const scopeCovered = 'function scopeCovered(identity,old,version,members,site,key){';
const selections = [
  { fixture: 'members', mounted: n => n },
  { fixture: 'member-scroller', mounted: n => n },
  { fixture: 'member-window', mounted: () => 8 },
];

function excessVisits(readings) {
  return readings.flatMap(({ mode, size, fixture, arm, draft, counter }) =>
    Object.entries({ draft, counter }).filter(([, count]) => count !== 0)
      .map(([action, count]) => ({ mode, size, fixture, ...(arm ? { arm } : {}), action, count })));
}

describe('covered collection membership', () => {
  let temp, browser, server, served, rows, requests, delayed, requestSite, chunks;
  beforeAll(async () => {
    if (!process.env.EXACT_TURN_CASES) {
      temp = mkdtempSync(join(tmpdir(), 'exact-covered-'));
      const build = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'turn-correctness', 'covered_members'], {
        env: { ...process.env, CARGO_INCREMENTAL: '0', EXACT_TURN_CASES: temp },
        stdout: 'inherit', stderr: 'inherit',
      });
      expect(await build.exited).toBe(0);
    }
    server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const path = new URL(req.url).pathname;
      if (chunks.has(path)) return new Response(chunks.get(path), { headers: { 'content-type': 'text/javascript' } });
      if (requestSite) {
        const { root, probe } = requestSite;
        const table = await Bun.file(join(root, 'routes.json')).json();
        return new Response(probe(await Bun.file(join(root, documentFor(table, path).document)).text()),
          { headers: { 'content-type': 'text/html' } });
      }
      if (path.startsWith('/rows/')) {
        requests++;
        if (delayed && path === '/rows/1') {
          delayed.requested.resolve();
          return Response.json((await delayed.reply.promise) ?? []);
        }
        return Response.json(rows);
      }
      return new Response(served, { headers: { 'content-type': 'text/html' } });
    } });
    browser = await cdpBrowser();
  }, 120000);
  afterAll(async () => {
    await browser?.close();
    server?.stop(true);
    if (temp) rmSync(temp, { recursive: true, force: true });
  });

  async function page(mode, size, run, { fixture = 'members', counted = false, eager = false, first = 0, mutate = s => s, requestSeed, kernelSeed = s => s, perVisit = false } = {}) {
    rows = Array.from({ length: size }, (_, id) => first + id);
    requests = 0;
    const name = fixture + '-' + mode;
    const selector = fixture.startsWith('member-selector-');
    const owned = fixture.startsWith('member-owned-version-');
    const withChunks = fixture.startsWith('member-request');
    const replacing = fixture === 'member-replace';
    const hasResource = fixture === 'member-selector-array' || !selector && !owned && !withChunks && !replacing && !fixture.startsWith('member-gates');
    const root = join(temp ?? process.env.EXACT_TURN_CASES, name);
    served = readFileSync(root + '.html', 'utf8');
    if (hasResource) served = once(served, 'https://covered.example/rows/', new URL('/rows/', server.url).href);
    const shared = /^member-(?:draft-)?(shared|routed|deep-|leaf)/.test(fixture);
    const probe = source => mutate(counted ? instrument(source, eager, shared, perVisit) : source);
    const map = served.match(/<script type="importmap">(.*?)<\/script>/s);
    const entries = map ? Object.entries(JSON.parse(map[1]).integrity) : [];
    const sri = source => 'sha256-' + Bun.CryptoHasher.hash('sha256', source, 'base64url');
    const originals = entries.map(([path, digest]) => {
      const source = readFileSync(join(root, path), 'utf8');
      expect(sri(source)).toBe(digest);
      return source;
    });
    // Selectors can put the reader and its name table in separate modules.
    const changed = withChunks ? originals.map(js => js.includes('function scopeCovered(')
      ? kernelSeed(probe(js)) : requestSeed ? requestSeed(js) : js)
      : entries.length ? probe(originals.join('\0')).split('\0') : [];
    chunks = new Map(entries.map(([path], i) => [path, changed[i]]));
    const documentProbe = html => {
      if (!map) return kernelSeed(probe(html));
      for (const [path, digest] of entries) html = html.replace(digest, sri(chunks.get(path)));
      return html;
    };
    requestSite = withChunks ? { root, probe: documentProbe } : null;
    if (!withChunks) served = documentProbe(served);
    const { targetId, sessionId } = await browser.page();
    const send = (method, params = {}) => browser.cdp.send(method, params, sessionId);
    const started = new Map(), aborted = [];
    const observe = event => {
      if (event.sessionId !== sessionId) return;
      if (event.method === 'Network.requestWillBeSent') started.set(event.params.requestId, new URL(event.params.request.url).pathname);
      if (event.method === 'Network.loadingFailed' && event.params.canceled) aborted.push(started.get(event.params.requestId));
    };
    browser.cdp.listeners.push(observe);
    const evaluate = async expression => {
      const response = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
      if (response.exceptionDetails) throw Error(JSON.stringify(response.exceptionDetails));
      return response.result.value;
    };
    try {
      await send('Page.enable');
      await send('Network.enable');
      await send('Page.addScriptToEvaluateOnNewDocument', {
        source: `globalThis.errors=[];addEventListener('error',event=>errors.push(event.message === 'Uncaught ' ? String(event.error) : event.message));
          if (${withChunks}) {
            addEventListener('unhandledrejection',event=>errors.push(String(event.reason)));
            navigation.addEventListener('navigateerror',event=>errors.push(event.message === 'Uncaught ' ? String(event.error) : event.message));
          }
          let covered=false,coveredVisits=0,coveredDetail=0,payloadReads=0,gateReads=0,comparingMembers=false;
          let memberWalks=[],visibleComparisons=0,comparingVisible=false;
          function compareVisible(read){comparingVisible=true;try{return read()}finally{comparingVisible=false}}
          let nameTests=0,selectingMembers=false;
          function compareNames(read){selectingMembers=true;try{return read()}finally{selectingMembers=false}}
          function compareMembers(read){comparingMembers=true;try{return read()}finally{comparingMembers=false}}
          globalThis.get=id=>document.querySelector('[data-testid="'+id+'"]');
          globalThis.click=id=>get(id).click();`,
      });
      if (fixture.endsWith('window') || fixture.endsWith('deep-stack')) await resize(send, 700);
      await send('Page.navigate', { url: server.url.href });
      const loaded = hasResource ? `get('loaded')?.textContent==='${size}'` : 'true';
      const ready = replacing ? "get('open')?.onclick" : withChunks ? "get('detail')" : selector ? "get('increment')?.onclick" : owned ? "get('first')"
        : shared ? "get('collection')?.onclick" : `get('row-${first}')?.onclick`;
      await fixtureReady({ evaluate }, name, `document.readyState==='complete' && ${loaded} && !!(${ready})`);
      // A deferred release installs the click handler on the first interaction.
      if (owned) await evaluate("get('first').dispatchEvent(new PointerEvent('pointerdown',{bubbles:true}))");
      if (owned) expect(await evaluate("!!get('first').onclick")).toBe(true);
      if (withChunks && map) await evaluate('import(regionPress).then(()=>{})');
      if (shared) {
        const selector = '[data-testid="home-list"]';
        const coldHome = await evaluate(`new DOMParser().parseFromString(${JSON.stringify(served)},'text/html')
          .querySelector(${JSON.stringify(selector)}).textContent`);
        expect(await evaluate("get('home-list').textContent")).toBe(coldHome);
      }
      expect(requests).toBe(hasResource ? 1 : 0);
      const result = await run(evaluate, send, aborted);
      expect(await evaluate('errors')).toEqual([]);
      return result;
    } finally {
      delayed?.reply.resolve();
      delayed = undefined;
      browser.cdp.listeners.splice(browser.cdp.listeners.indexOf(observe), 1);
      await browser.cdp.send('Target.closeTarget', { targetId });
    }
  }

  const missFixture = 'member-routed-cache-miss';
  const detailNodes = `(()=>{
    const root=get('pane-detail'), walker=document.createTreeWalker(root,NodeFilter.SHOW_ALL);
    const nodes=[root];
    while(walker.nextNode())nodes.push(walker.currentNode);
    return nodes;
  })()`;
  const draftState = `(()=>{
    const nodes=${detailNodes};
    return [nodes.length===draftNodes.length&&nodes.every((node,i)=>node===draftNodes[i]),
      get('draft-local--1')===field,get('draft-local--1')?.value??null,field.selectionStart,field.selectionEnd,
      field.selectionDirection,scroller.scrollTop,check.checked];
  })()`;
  const nativeDraft = [true, true, 'covered draft', 2, 8, 'backward', 24, true];

  async function afterRefusals(mode) {
    return page(mode, 8, async (evaluate, send) => {
      await evaluate("click('open-pane');click('detail')");
      await fixtureReady({ evaluate }, 'draft field', "!!get('draft-local--1')?.getClientRects().length");
      await evaluate(frames);
      await evaluate(`globalThis.field=get('draft-local--1');globalThis.check=get('draft-check--1');
        globalThis.scroller=get('draft-scroll--1');globalThis.draftNodes=${detailNodes};
        check.click();field.focus();`);
      await send('Input.insertText', { text: 'covered draft' });
      await evaluate("field.setSelectionRange(2,8,'backward');scroller.scrollTop=24;click('home')");
      await evaluate(frames);
      expect(await evaluate("!!field.closest('[inert]')")).toBe(true);
      const focus = "navigation.entries().findLast(e=>new URL(e.url).pathname==='/detail').getState().focus";
      const savedFocus = await evaluate(focus);
      expect(savedFocus?.length).toBeGreaterThan(0);
      const refusals = await evaluate('globalThis.refusals??0');
      for (let i = 1; i <= 2; i++) {
        await evaluate("click('refuse')");
        expect(await evaluate('globalThis.refusals')).toBe(refusals + i);
        expect(await evaluate(draftState)).toEqual(nativeDraft);
      }
      await evaluate("click('increment');click('increment')");
      expect(await evaluate("[location.pathname,get('count').textContent]")).toEqual(['/', '2']);
      const covered = await evaluate(draftState);
      expect(await evaluate(focus)).toEqual(savedFocus);
      await evaluate("click('detail')");
      await fixtureReady({ evaluate }, 'revealed draft', "location.pathname==='/detail' && !!get('draft-local--1')");
      return { covered, revealed: await evaluate(draftState) };
    }, { fixture: missFixture, mutate: source => once(source, 'function cacheRefuse(){',
      'function cacheRefuse(){globalThis.refusals=(globalThis.refusals??0)+1;') });
  }

  for (const mode of modes) {
    test(mode + ' leaves a never-shown covered editor absent until reveal', async () => {
      await page(mode, 8, async evaluate => {
        expect(await evaluate("!!get('pane-detail')")).toBe(false);
        await evaluate("click('open-pane');click('increment');click('increment')");
        expect(await evaluate("[location.pathname,get('count').textContent,!!get('pane-detail').closest('[inert]'),!!get('draft-local--1')]"))
          .toEqual(['/', '2', true, false]);
        if (mode === 'dev') {
          expect(await evaluate("document.body.sessionHost.texts('pane-detail')")).toEqual([]);
          await evaluate("click('increment')");
          expect(await evaluate("!!get('draft-local--1')")).toBe(false);
        }
        await evaluate("click('detail')");
        expect(await evaluate("[location.pathname,!!get('draft-local--1')]")).toEqual(['/detail', true]);
      }, { fixture: missFixture });
    }, 30000);

    test(mode + ' preserves a mounted covered editor through two refused and two accepted turns', async () => {
      expect(await afterRefusals(mode)).toEqual({ covered: nativeDraft, revealed: nativeDraft });
    }, 30000);
  }

  async function nestedClick(mode, seed = false) {
    return page(mode, 8, async evaluate => {
      await evaluate("click('open-pane');click('detail');globalThis.field=get('draft-local--1');field.value='draft';click('home')");
      await evaluate(`get('query').focus();
        navigation.addEventListener('currententrychange',()=>click('increment'),{once:true});
        globalThis.refuseOuter=true;click('detail');`);
      await fixtureReady({ evaluate }, 'nested counter', "globalThis.outerRefused&&get('count').textContent==='1'");
      expect(await evaluate("[location.pathname,get('draft-local--1')===field,field.value]")).toEqual(['/', true, 'draft']);
      await evaluate("click('increment');click('detail')");
      return evaluate("[location.pathname,get('count').textContent,get('draft-local--1')===field,field.value]");
    }, {
      fixture: missFixture,
      mutate: source => {
        if (seed) source = once(source, "if(cacheUndo){queueMicrotask(()=>turn(body));return;}", '');
        return once(source, 'prepared=view();commitView();',
          `prepared=view();if(globalThis.refuseOuter&&routeTop()[2]==='/detail'){
            globalThis.refuseOuter=false;
            const detail=[...regionCache].find(([,entry])=>entry.value.some(row=>row.attrs?.['data-testid']==='detail-panel'));
            if(!detail)throw Error('Expected the prepared detail record');
            globalThis.outerRefused=true;regionCache.delete(detail[0]);
            throw Error('Refuse outer route preparation');
          }commitView();`);
      },
    });
  }

  for (const mode of modes) {
    test(mode + ' keeps the nested click and rolls back the outer covered preparation', async () => {
      const settled = ['/detail', '2', true, 'draft'];
      expect(await nestedClick(mode)).toEqual(settled);
      const seeded = await nestedClick(mode, true);
      expect(seeded[1]).toBe('1');
      expect(seeded).not.toEqual(settled);
    }, 30000);

    test(mode + ' rolls back a failed-resource view that also throws', async () => {
      const run = seed => page(mode, 8, async evaluate => {
        await evaluate("click('open-pane');click('detail');globalThis.field=get('draft-local--1');field.value='draft';click('home')");
        rows = [...rows, 8];
        await evaluate("globalThis.rejectReply=true;click('reload')");
        await fixtureReady({ evaluate }, 'failed-resource verdict', 'globalThis.replyVerdict!==undefined');
        const reading = await evaluate("[replyVerdict,failedMark,failedCacheRestored,location.pathname,get('draft-local--1')===field]");
        if (!seed) {
          await evaluate("click('recover')");
          expect(await evaluate("[get('resource-state').textContent,get('loaded').textContent]")).toEqual(['failed', '8']);
          await evaluate("click('increment');click('detail')");
          expect(await evaluate("[location.pathname,get('draft-local--1')===field,field.value]")).toEqual(['/detail', true, 'draft']);
        }
        return reading;
      }, { fixture: 'member-routed-failed', mutate: source => failedResourceProbe(source, seed) });
      expect(await run(false)).toEqual(['CommitRefused', true, true, '/', true]);
      expect(await run(true)).toEqual(['CommitRefused', true, false, '/', true]);
    }, 30000);
  }

  function failedResourceProbe(source, seed) {
    source = once(source, 'const result=turn(apply(decodeReply(entry,reply)));',
      `if(globalThis.rejectReply)globalThis.failureBefore=[...regionCache];
       const result=turn(apply(decodeReply(entry,reply)));`);
    const delivery = /return result==='CommitRefused'\?(\((?:reply\.refused\?\.\(turn\.error\),)?failedTurn\([^)]*\),verdict=result\)):/.exec(source);
    if (!delivery) throw Error('Expected failed resource delivery');
    source = once(source, delivery[0], `return result==='CommitRefused'?(()=>{
      const delivered=${delivery[1]};globalThis.replyVerdict=delivered;
      globalThis.failedMark=resources[0].failed;globalThis.failedCacheRestored=
        failureBefore.length===regionCache.size&&failureBefore.every(([key,value])=>regionCache.get(key)===value);
      return delivered;})():`);
    return seed ? once(source, 'prepared=view();commitView();',
      'if(globalThis.rejectReply&&resources[0].failed)cacheUndo=null;prepared=view();commitView();') : source;
  }

  async function acceptedJournalReadings(seed = false) {
    const readings = [];
    for (const size of [8, 64]) for (const leaves of [false, true]) {
      readings.push(await page('dev', size, async evaluate => {
        await evaluate("click('detail');click('collection');click('home')");
        expect(await evaluate("get('rows').children.length")).toBe(size);
        return { size, leaves, ...await evaluate(`(()=>{
          coveredVisits=0;globalThis.journalReading=undefined;
          const start=performance.now();click('increment');
          return { ...journalReading, rows:coveredVisits, ms:performance.now()-start, count:get('count').textContent };
        })()`) };
      }, {
        fixture: leaves ? 'member-draft-leaf' : 'member-draft-routed',
        counted: true,
        mutate: source => acceptedJournalProbe(source, seed),
      }));
    }
    return readings;
  }

  function acceptedJournalProbe(source, seed) {
    source = once(source, 'commitView();cacheUndo=null;',
      "globalThis.journalReading={entries:cacheUndo.length,replaced:globalThis.replaced};commitView();cacheUndo=null;");
    source = once(source, 'cacheUndo=[];', 'cacheUndo=[];globalThis.replaced=0;');
    source = once(source, 'function save(key,value){',
      'function save(key,value){if(cacheUndo&&!Object.is(cache.get(key),value))globalThis.replaced++;');
    source = once(source, 'const previous=entry.memberInputs;',
      'const previous=entry.memberInputs;if(cacheUndo&&(inputs.length!==previous.length||inputs.some((value,i)=>!Object.is(value,previous[i]))))globalThis.replaced++;');
    if (source.includes('function leafLinks(')) {
      const row = 'const value=rows[at];';
      source = once(source, row, row + "if(value?.attrs?.['data-testid']?.startsWith('row-'))coveredVisits++;");
    }
    if (seed) source = once(source, 'const previous=entry.memberInputs;',  'const previous=entry.memberInputs;cacheUndo?.push(()=>{});');
    return source;
  }

  function acceptedJournalBound(row) {
    expect(row.count).toBe('1');
    expect(row.entries).toBe(row.replaced);
    expect(row.rows).toBe(0);
  }

  test('an unrelated accepted turn journals only replacements at 8 and 64 covered rows', async () => {
    const rows = await acceptedJournalReadings();
    console.info('COVERED_ACCEPTED_JOURNAL=' + JSON.stringify(rows));
    rows.forEach(acceptedJournalBound);
  }, 30000);

  test('the accepted journal bound refuses a redundant membership write', async () => {
    const rows = await acceptedJournalReadings(true);
    console.info('COVERED_ACCEPTED_JOURNAL_SEED=' + JSON.stringify(rows));
    for (const row of rows) {
      expect(row.entries).toBeGreaterThan(row.replaced);
      expect(() => acceptedJournalBound(row)).toThrow();
    }
  }, 30000);

  const gateFlip = (mode, fixture, kernelSeed) =>
      page(mode, 0, async (evaluate, send) => {
        const goto = async (id, path) => {
          await evaluate(`click('${id}')`);
          await fixtureReady({ evaluate }, path, `errors.length>0 ||
            (location.pathname==='${path}' && get('route')?.textContent==='${id}')`);
          expect(await evaluate('errors')).toEqual([]);
        };
        await evaluate("click('increment')");
        expect(await evaluate("get('count').textContent")).toBe('1');
        await goto('home', '/home');
        if (mode === 'release') {
          expect(await evaluate("performance.getEntriesByType('resource').filter(entry=>new URL(entry.name).pathname.startsWith('/regions/')).length"))
            .toBeGreaterThanOrEqual(2);
        }
        await goto('detail', '/detail');
        expect(await evaluate("get('detail-row').textContent")).toBe('Detail row');
        await goto('away', '/away');
        expect(await evaluate("!!get('detail-row')?.closest('[inert]')")).toBe(true);
        await evaluate("get('draft').focus()");
        await send('Input.insertText', { text: 'k' });
        await fixtureReady({ evaluate }, 'draft', "get('edited').textContent==='k'");
        await evaluate("click('toggle')");
        await goto('detail', '/detail');
        expect(await evaluate("[!!get('detail-row'),get('nested-row').textContent]"))
          .toEqual([false, 'Nested row']);
        await goto('away', '/away');
        expect(await evaluate("get('draft').value")).toBe('k');
      }, { fixture, kernelSeed });

  for (const mode of modes) for (const fixture of ['member-request', 'member-request-group']) {
    test(mode + ' request chunks keep covered rows current across a gate flip (' + fixture + ')', () => gateFlip(mode, fixture), 30000);
  }

  // The kernel adopts the live document; a kernel that stays in early mode
  // queues its adopted controls for an activation that never runs, and an
  // edit is undone.
  test('release request chunks refuse a kernel that stays in early mode', async () => {
    let seeded = 0;
    // The probe also passes each document; only the kernel carries the anchor.
    const seed = js => js.includes('function scopeCovered(')
      ? (seeded++, once(js, 'patch(r,source);for(const [n,v]of controlEarly)n.model=v;controlEarly=null;', 'patch(r,source);')) : js;
    await expect(gateFlip('release', 'member-request', seed)).rejects.toThrow(/Expected: "k"\s+Received: ""/);
    expect(seeded).toBeGreaterThan(0);
  }, 30000);

  test('release request chunks fall back to cold Home without the local name table', async () => {
    const declaration = 'const routeMemberTable0={__proto__:null,["detail"]:0,["home"]:0};';
    let removed = 0;
    await page('release', 0, async evaluate => {
      await evaluate("globalThis.initialPage=true;click('increment');click('home')");
      await fixtureReady({ evaluate }, 'cold Home fallback', "!globalThis.initialPage && location.pathname==='/home' && get('route')?.textContent==='home'");
      expect(await evaluate('sessionStorage.coldReason')).toBe('ReferenceError: routeMemberTable0 is not defined');
      expect(await evaluate("get('count').textContent")).toBe('0');
    }, {
      fixture: 'member-request-group',
      requestSeed: js => {
        if (!js.includes(declaration)) return js.replace('if(loaded)regionFallback(e,error);',
          'sessionStorage.coldReason=String(error);if(loaded)regionFallback(e,error);');
        removed++;
        return once(js, declaration, '');
      },
    });
    expect(removed).toBeGreaterThan(0);
  }, 30000);

  for (const mode of modes) {
    test(mode + ' member vectors replace a different entity with a fresh visit in place', async () => {
      await page(mode, 0, async evaluate => {
        await evaluate("click('open')");
        const [id, entry] = await evaluate("[get('current').textContent,navigation.currentEntry.key]");
        expect(id).not.toBe('0');
        expect(await evaluate("[location.pathname,!!get('first-row'),!!get('second-row')]"))
          .toEqual(['/first', true, false]);
        await evaluate("click('swap')");
        expect(await evaluate('navigation.currentEntry.key')).toBe(entry);
        const replaced = await evaluate("[location.pathname,get('current').textContent,!!get('first-row'),!!get('second-row')]");
        await evaluate("click('cover')");
        expect(await evaluate("location.pathname")).toBe('/away');
        await evaluate("click('uncover')");
        const uncovered = await evaluate("[location.pathname,get('current').textContent,!!get('first-row'),!!get('second-row')]");
        console.info('REPLACE_VECTORS=' + JSON.stringify({ mode, replaced, uncovered }));
        expect(replaced).toEqual(['/second', String(Number(id) + 1), false, true]);
        expect(uncovered).toEqual(replaced);
      }, { fixture: 'member-replace' });
    });

    for (const [kind, action] of [['distinct', 'toggle'], ['extra', 'flip-extra']]) {
      test(mode + ' member vectors in request publication select covered Home rows (' + kind + ')', async () => {
        await page(mode, 0, async evaluate => {
          for (const route of ['home', 'detail', 'away']) {
            await evaluate(`click('${route}')`);
            await fixtureReady({ evaluate }, route, `errors.length || (location.pathname==='/${route}' && get('route')?.textContent==='${route}')`);
            expect(await evaluate('errors')).toEqual([]);
            await evaluate(frames);
          }
          expect(await evaluate("!!get('home-row')?.closest('[inert]') && !!get('detail-row')?.closest('[inert]')")).toBe(true);
          const [home, detail] = await evaluate("[get('home-id').textContent,get('detail-id').textContent]");
          const reading = await evaluate(`(()=>{memberWalks=[];const start=performance.now();click('${action}');
            return {walks:memberWalks,ms:performance.now()-start};})()`);
          console.info('REQUEST_VECTORS=' + JSON.stringify({ mode, kind, ...reading }));
          // Development runs the unspecialized view, which still contains the nested arm.
          expect(reading.walks.filter(([id]) => id === home)).toEqual(mode === 'release' ? [] : [[home, 1]]);
          if (kind === 'distinct') expect(reading.walks).toContainEqual([detail, 0]);
          await evaluate("click('detail')");
          await fixtureReady({ evaluate }, 'uncovered detail', "get('route')?.textContent==='detail' && location.pathname==='/detail'");
          expect(await evaluate("[!!get('detail-row'),!!get('nested-row'),!!get('home-row')]"))
            .toEqual(kind === 'distinct' ? [false, true, true] : [true, false, true]);
        }, { fixture: 'member-request-' + kind, counted: true, perVisit: true });
      });
    }
  }

  function countVisibleComparisons(source) {
    const read = 'const inputs=version(site,key);';
    source = once(source, read, read + `if(members&&JSON.parse(key).at(-1)[1].split(':',1)[0]==='0')
      globalThis.readVisible=fresh=>{
        const resource=fresh&&resources[0],original=resource?.value;
        if(resource)resource.value=original.slice();
        try{return compareVisible(()=>shapeSameInputs(version(site,key),inputs))}
        finally{if(resource)resource.value=original}
      };`);
    const compare = 'for(let i=0;i<a.length;i++)if(!cacheEqual(a[i],b[i]))return false;';
    return once(source, compare, `for(let i=0;i<a.length;i++){
      if(comparingVisible){if(a[i]===true)visibleComparisons++;if(a===resources[0]?.value)payloadReads++}
      if(!cacheEqual(a[i],b[i]))return false;
    }`);
  }

  async function visibleGroupReadings(mode, seed = source => source) {
    const readings = [];
    for (const [gates, rows] of [[2, 0], [16, 0], [2, 8], [2, 64]]) {
      const fixture = rows ? 'member-selector-array' : 'member-selector-distinct-' + gates;
      readings.push(await page(mode, rows, async evaluate => {
        const reading = await evaluate(`(()=>{visibleComparisons=payloadReads=0;const start=performance.now();const hit=readVisible(${rows > 0});
          return {hit,count:visibleComparisons,payload:payloadReads,ms:performance.now()-start};})()`);
        expect(reading.hit).toBe(true);
        console.info('VISIBLE_COMPARISONS=' + JSON.stringify({ mode, gates, rows, ...reading }));
        return reading;
      }, { fixture, mutate: source => countVisibleComparisons(seed(source)) }));
    }
    return readings.map(({ count, payload }) => [count, payload]);
  }

  for (const mode of modes) {
    test(mode + ' member vectors compare each gate and resource element once on an unchanged visible read', async () => {
      expect(await visibleGroupReadings(mode)).toEqual([[2, 0], [16, 0], [2, 8], [2, 64]]);
    });

    test(mode + ' member vectors count duplicate values in a visible read', async () => {
      const seed = source => {
        const reader = source.match(/(function j\d+\([^)]*,m(?:,w,n,t)?\)\{return )([^}]+)}/);
        expect(reader).not.toBeNull();
        return once(source, reader[0], reader[1] +
          `(values=>m?values:[true,...(values.includes(resources[0]?.value)?[resources[0].value]:[]),...values])(${reader[2]})}`);
      };
      expect(await visibleGroupReadings(mode, seed)).toEqual([[3, 0], [17, 0], [3, 16], [3, 128]]);
    });

  }

  function seedGroupInputs(source, seed, lastGate) {
    const root = /"zhome"\?m\?\[(s\d+)(?=[,\]])/.exec(source);
    const other = new RegExp(`"arm${String(lastGate).padStart(2, '0')}"\\?m\\?\\[(s\\d+)(?=[,\\]])`).exec(source);
    expect(root).not.toBeNull();
    expect(other).not.toBeNull();
    expect(root[1]).not.toBe(other[1]);
    if (seed === 'shared') {
      const arms = [...source.matchAll(/"arm\d+"\?m\?\[(s\d+)(?=[,\]])/g)];
      expect(arms).toHaveLength(lastGate);
      for (const [arm, input] of arms) source = once(source, arm, arm.replace(input, root[1]));
      return source;
    }
    const delimiter = source[other.index + other[0].length];
    return once(source, other[0] + delimiter, other[0].slice(0, -other[1].length) + (delimiter === ',' ? '' : ']'));
  }

  async function distinctGroupReadings(mode, seed) {
    const readings = [];
    for (const gates of [2, 16]) {
      const lastGate = gates - 1;
      readings.push(await page(mode, 0, async evaluate => {
        const home = await evaluate("get('visit-0').dataset.testid.slice(6)");
        await evaluate(`click('go-${lastGate}')`);
        const other = await evaluate("document.querySelector('[data-testid^=visit-]:not([data-testid=visit-0])').dataset.testid.slice(6)");
        await evaluate("click('away')");
        const mounted = await evaluate(`Array.from(document.querySelectorAll('[data-testid^="visit-"]'))
          .filter(node=>node.closest('[inert]')).map(node=>node.dataset.testid.slice(6)).sort()`);
        expect(mounted).toEqual([home, other].sort());
        const steps = [];
        for (const [gate, selected, rows] of [['toggle', home, 0], ['toggle-' + lastGate, other, 0],
          ['toggle', home, 1], ['toggle-' + lastGate, other, 1]]) {
          const reading = await evaluate(`(()=>{memberWalks=[];const start=performance.now();click('${gate}');
            return {walks:memberWalks.sort(),ms:performance.now()-start};})()`);
          steps.push({ gate, selected, rows, ...reading });
        }
        console.info('DISTINCT_GROUPS=' + JSON.stringify({ mode, gates, seed, home, other, steps }));
        return { home, other, steps };
      }, {
        fixture: 'member-selector-distinct-' + gates, counted: true, perVisit: true,
        mutate: source => seed ? seedGroupInputs(source, seed, lastGate) : source,
      }));
    }
    return readings;
  }

  function assertDistinctGroups({ steps }) {
    for (const { selected, rows, walks } of steps) expect(walks).toEqual([[selected, rows]]);
  }

  for (const mode of modes) {
    test(mode + ' member vectors enumerate only the visits of the changed group', async () => {
      (await distinctGroupReadings(mode)).forEach(assertDistinctGroups);
    });
    test(mode + ' member vectors refuse a shared covered input across distinct groups', async () => {
      for (const reading of await distinctGroupReadings(mode, 'shared')) {
        expect(() => assertDistinctGroups(reading)).toThrow();
        expect(reading.steps[0].walks).toEqual([[reading.home, 0], [reading.other, 1]].sort());
        expect(reading.steps[1].walks).toEqual([]);
      }
    });
    test(mode + ' member vectors refuse a missing covered input', async () => {
      for (const reading of await distinctGroupReadings(mode, 'dropped')) {
        expect(() => assertDistinctGroups(reading)).toThrow();
        expect(reading.steps[0].walks).toEqual([[reading.home, 0]]);
        expect(reading.steps[1].walks).toEqual([]);
      }
    });
  }

  function resize(send, height) {
    return send('Emulation.setDeviceMetricsOverride', { width: 800, height, mobile: false, deviceScaleFactor: 1 });
  }

  function countPayloadReads(source) {
    const covered = 'scopeCovered(identity,old,version,members,site,key):old';
    source = once(source, covered, 'compareMembers(()=>scopeCovered(identity,old,version,members,site,key)):old');
    const read = 'for(let i=0;i<a.length;i++)if(!cacheEqual(a[i],b[i]))return false;';
    return once(source, read,
      'for(let i=0;i<a.length;i++){if(comparingMembers&&a===resources[0].value)payloadReads++;if(!cacheEqual(a[i],b[i]))return false;}');
  }

  async function equalReplyReadings(fixture, seed = s => s) {
    const readings = [];
    for (const mode of modes) for (const size of sizes) {
      readings.push(await page(mode, size, async evaluate => {
        const cover = fixture.startsWith('member-shared') ? "click('collection');click('home')" : "click('search')";
        const held = delayed = { requested: Promise.withResolvers(), reply: Promise.withResolvers() };
        await evaluate(`${cover};payloadReads=0;click('reload');`);
        await held.requested.promise;
        expect(await evaluate(`[get('status').textContent,!!get('rows').closest('[inert]')]`)).toEqual(['pending', true]);
        held.reply.resolve(rows);
        await fixtureReady({ evaluate }, 'equal resource reply', `get('status')?.textContent==='ready'`);
        expect(requests).toBe(2);
        const replyReads = await evaluate('payloadReads');
        if (fixture === 'member-equal') expect(replyReads).toBeGreaterThanOrEqual(size);
        const turns = [];
        for (let turn = 1; turn <= 10; turn++) {
          const ms = await evaluate(`(()=>{payloadReads=0;const start=performance.now();click('increment');return performance.now()-start})()`);
          await evaluate(frames);
          expect(await evaluate(`get('count').textContent`)).toBe(String(turn));
          turns.push({ reads: await evaluate('payloadReads'), ms });
        }
        return { mode, size, replyReads, turns };
      }, { fixture, mutate: source => countPayloadReads(seed(source)) }));
    }
    return readings;
  }

  for (const [fixture, label] of [['member-equal', 'COVERED'], ['member-shared-equal', 'SHARED']]) {
    test(fixture + ' reads zero payload elements on ten turns after an equal reply', async () => {
      const readings = await equalReplyReadings(fixture);
      console.info(label + '_EQUAL_REPLY=' + JSON.stringify(readings));
      expect(readings.map(({ turns }) => turns.map(({ reads }) => reads))).toEqual(
        modes.flatMap(() => sizes.map(() => Array(10).fill(0))));
    }, 30000);

    test(fixture + ' rereads the entire payload on every turn when keeping the old reference', async () => {
      const equal = '{cacheMembership(old,inputs);return old;}';
      const readings = await equalReplyReadings(fixture, source => once(source, equal, 'return old;'));
      console.info(label + '_EQUAL_REPLY_SEED=' + JSON.stringify(readings));
      expect(readings.map(({ size, turns }) => turns.filter(({ reads }) => reads >= size).length))
        .toEqual([10, 10, 10, 10]);
    }, 30000);
  }

  function countGateReads(source) {
    const region = 'function region(id,key,visible,version,compute,members,site){';
    return once(source, region, region + `
      version=new Proxy(version,{apply(target,self,args){
        const values=Reflect.apply(target,self,args);
        if(visible)gateReads+=values.filter(value=>value===true).length;
        return values;
      }});`);
  }

  async function visibleReadings(seed = s => s) {
    const readings = [];
    for (const mode of modes) for (const gates of [1, 16]) {
      readings.push(await page(mode, 0, async evaluate => {
        expect(await evaluate(`get('rows').children.length`)).toBe(gates);
        const ms = await evaluate(`gateReads=0;const start=performance.now();click('row-0');performance.now()-start`);
        await evaluate(frames);
        expect(await evaluate(`[get('count').textContent,!!get('rows').closest('[inert]')]`)).toEqual(['1', false]);
        return { mode, gates, reads: await evaluate('gateReads'), ms };
      }, { fixture: 'member-gates-' + gates, mutate: source => countGateReads(seed(source)) }));
    }
    return readings;
  }

  test('a visible cache miss reads each membership gate once per publication attempt', async () => {
    const readings = await visibleReadings();
    console.info('VISIBLE_GATE_READS=' + JSON.stringify(readings));
    expect(readings.map(({ reads }) => reads)).toEqual([1, 16, 1, 16]);
  }, 30000);

  test('reading the narrow version separately exceeds the main visible gate counts', async () => {
    const readings = await visibleReadings(source => once(source, 'memberInputs:inputs,members:members?',
      'memberInputs:version(site,key,true),members:members?'));
    console.info('VISIBLE_GATE_READS_SEED=' + JSON.stringify(readings));
    expect(readings.map(({ reads }) => reads)).toEqual([2, 32, 2, 32]);
  }, 30000);

  async function retirementReadings(seed = s => s) {
    const readings = [];
    for (const mode of modes) for (const kind of ['window', 'resource']) {
      readings.push(await page(mode, 8, async (evaluate, send) => {
        for (const id of [0, 7]) {
          await evaluate(`get('draft-${id}').focus()`);
          await send('Input.insertText', { text: 'edited' + id });
        }
        const drafts = `[get('draft-0').value,get('draft-7').value]`;
        expect(await evaluate(drafts)).toEqual(['edited0', 'edited7']);
        await evaluate(`globalThis.lastRow=get('row-7');click('search')`);
        const states = kind === 'window' ? ['short', 'tall'] : ['7', '8'];
        for (const [i, state] of states.entries()) {
          if (kind === 'window') {
            await resize(send, i === 0 ? 500 : 700);
          } else {
            rows = i === 0 ? rows.slice(0, 7) : [...rows, 7];
            await evaluate(`click('reload')`);
          }
          const readout = kind === 'window' ? 'height' : 'loaded';
          await fixtureReady({ evaluate }, 'covered membership ' + state, `get('${readout}')?.textContent==='${state}'`);
          expect(await evaluate(`[location.pathname,lastRow.isConnected,!!lastRow.closest('[inert]')]`))
            .toEqual(['/search', true, true]);
        }
        if (kind === 'resource') expect(requests).toBe(3);
        await evaluate(`click('home')`);
        await fixtureReady({ evaluate }, 'uncovered drafts', `get('draft-7') && !get('draft-7').closest('[inert]')`);
        expect(await evaluate(`get('rows').children.length`)).toBe(8);
        return { mode, kind, drafts: await evaluate(drafts) };
      }, { fixture: 'member-retire-' + kind, mutate: source => seed(source, kind) }));
    }
    return readings;
  }

  test('shrinking and restoring under cover retires the removed draft before uncover', async () => {
    const readings = await retirementReadings();
    console.info('COVERED_RETIREMENT=' + JSON.stringify(readings));
    expect(readings.map(({ drafts }) => drafts)).toEqual(Array(4).fill(['edited0', '']));
  }, 30000);

  test('skipping covered retirement retains the removed draft in both journeys and modes', async () => {
    const readings = await retirementReadings(source => once(source, scopeCovered, scopeCovered + 'return old;'));
    console.info('COVERED_RETIREMENT_SEED=' + JSON.stringify(readings));
    expect(readings.map(({ drafts }) => drafts)).toEqual(Array(4).fill(['edited0', 'edited7']));
  }, 30000);

  test('retaining a pruned viewport cache restores the stale draft', async () => {
    const readings = await retirementReadings((source, kind) => kind === 'window'
      ? once(source, "next.entries.delete('b|'+id);if(viewportRegions.has(id)){bindingCache.delete(id);viewportForget(id);}",
        "if(!viewportRegions.has(id))next.entries.delete('b|'+id);")
      : source);
    console.info('COVERED_VIEWPORT_CACHE_SEED=' + JSON.stringify(readings));
    expect(readings.map(({ drafts }) => drafts)).toEqual(modes.flatMap(() => [['edited0', 'edited7'], ['edited0', '']]));
  }, 30000);

  async function changedMembership(evaluate, action) {
    const ms = await evaluate(`(()=>{coveredVisits=0;const start=performance.now();
      click('${action}');
      return performance.now()-start})()`);
    await evaluate(frames);
    return { visits: await evaluate('coveredVisits'), ms };
  }

  function changeFailures(readings) {
    return readings.flatMap(({ mode, size, fixture, changes }) =>
      Object.entries(changes ?? {}).filter(([, { visits, expected }]) => visits !== expected)
        .map(([action, { visits, expected }]) => ({ mode, size, fixture, action, visits, expected })));
  }

  function expectChanges(readings, count) {
    expect(readings.flatMap(({ changes }) => Object.values(changes ?? {}))).toHaveLength(count);
    expect(changeFailures(readings)).toEqual([]);
  }

  async function law(evaluate, send, size, mode, { fixture, mounted }) {
    const shownRows = mounted(size);
    await evaluate(`globalThis.retained=[...get('rows').children];
      click('search');get('query').focus();
      globalThis.trusted=false;get('query').addEventListener('input',e=>trusted=e.isTrusted,{once:true});
      coveredVisits=0;`);
    expect(await evaluate(`[location.pathname, get('rows').closest('[inert]')?.inert, retained.length]`))
      .toEqual(['/search', true, shownRows]);
    expect(await evaluate(`get('literal').textContent`)).toBe('version(site,key)');
    await evaluate(`globalThis.inputStart=0;globalThis.inputMs=0;
      const query=get('query');
      query.addEventListener('input',()=>inputStart=performance.now(),{capture:true,once:true});
      query.addEventListener('input',()=>inputMs=performance.now()-inputStart,{once:true});`);
    await send('Input.insertText', { text: 'a' });
    await evaluate(frames);
    const draftMs = await evaluate('inputMs');
    expect(await evaluate(`[trusted,get('query').value]`)).toEqual([true, 'a']);
    const draft = await evaluate('coveredVisits');
    await evaluate('coveredVisits=0');
    const counterMs = await evaluate('(()=>{const start=performance.now();click("increment");return performance.now()-start;})()');
    await evaluate(frames);
    const counter = await evaluate('coveredVisits');
    expect(await evaluate(`get('count').textContent`)).toBe('1');
    await evaluate(`click('home')`);
    expect(await evaluate(`[location.pathname,!!get('rows').closest('[inert]'),retained.every((row,i)=>row===get('rows').children[i])]`))
      .toEqual(['/', false, true]);
    await evaluate("click('search')");
    const rekey = await changedMembership(evaluate, 'rekey');
    return { mode, size, fixture, draft, counter, draftMs, counterMs, changes: {
      rekey: { ...rekey, expected: shownRows },
    } };
  }

  async function readings(eager = false) {
    const rows = [];
    for (const selection of selections) for (const mode of modes) for (const size of sizes) {
      rows.push(await page(mode, size, (e, send) => law(e, send, size, mode, selection),
        { fixture: selection.fixture, counted: true, eager }));
    }
    return rows;
  }

  // Count every key callback reached through a covered collection during one
  // accepted input and the two frames in which it settles. Both input closures
  // contain zero membership reads, independently of retained row count.
  test('one draft write or counter input visits zero covered members at both sizes and modes', async () => {
    const rows = await readings();
    console.info('COVERED_MEMBERS=' + JSON.stringify(rows));
    expect(excessVisits(rows)).toEqual([]);
    expectChanges(rows, modes.length * sizes.length * selections.length);
  }, 60000);

  test('performing covered enumeration on every publication exceeds the same zero bound', async () => {
    const rows = await readings(true);
    const violations = selections.flatMap(({ fixture, mounted }) => modes.flatMap(mode =>
      sizes.flatMap(size => ['draft', 'counter'].map(action => ({ mode, size, fixture, action, count: mounted(size) })))));
    console.info('COVERED_MEMBERS_SEED=' + JSON.stringify(excessVisits(rows)));
    expect(excessVisits(rows)).toEqual(violations);
  }, 60000);

  async function sharedReadings(eager = false, fixtures = ['member-shared', 'member-shared-scroller', 'member-shared-window']) {
    const readings = [];
    for (const fixture of fixtures) for (const mode of modes) for (const size of sizes) {
      const window = fixture.endsWith('window');
      const mounted = window ? 8 : size;
      readings.push(...await page(mode, size, async (evaluate, send) => {
        await evaluate("click('collection')");
        await fixtureReady({ evaluate }, fixture, "!!get('row-0') && get('rows').children.length===" + mounted);
        await evaluate("globalThis.retained=get('row-0')");
        const turns = [];
        for (const arm of window ? ['detail', 'collection'] : ['home', 'detail', 'collection', 'home']) {
          await evaluate(`(()=>{click('${arm}');get('query').focus();
            globalThis.inputMs=0;let start;
            get('query').addEventListener('input',()=>start=performance.now(),{capture:true,once:true});
            get('query').addEventListener('input',()=>inputMs=performance.now()-start,{once:true});
            coveredVisits=coveredDetail=0})()`);
          expect(await evaluate(`[location.pathname,get('rows').children.length,get('row-0')===retained,
            !!get('rows').closest('[inert]'),get('literal').textContent]`))
            .toEqual([arm === 'home' ? '/' : '/' + arm, mounted, true, arm !== 'collection', 'version(site,key,true)']);
          if (fixture === 'member-routed-count') {
            expect(await evaluate("[get('home-list').children.length,!!get('home-list').closest('[inert]')]"))
              .toEqual([3, arm !== 'home']);
          }
          await send('Input.insertText', { text: 'a' });
          await evaluate(frames);
          const [draft, draftDetail, draftMs] = await evaluate('[coveredVisits-coveredDetail,coveredDetail,inputMs]');
          const detailCovered = await evaluate("!!get('detail-row')?.closest('[inert]')");
          const counterMs = await evaluate(`(()=>{coveredVisits=coveredDetail=0;
            const start=performance.now();click('increment');return performance.now()-start})()`);
          await evaluate(frames);
          const [counter, counterDetail] = await evaluate('[coveredVisits-coveredDetail,coveredDetail]');
          expect(await evaluate("[get('query').value,get('count').textContent]"))
            .toEqual(['a'.repeat(turns.length + 1), String(turns.length + 1)]);
          turns.push({ mode, size, arm, fixture, mounted, draft, counter, draftDetail, counterDetail, detailCovered, draftMs, counterMs });
        }
        await evaluate(`click('collection');click('${window ? 'detail' : 'home'}')`);
        const rekey = await changedMembership(evaluate, 'rekey');
        const changes = { rekey: { ...rekey, expected: mounted } };
        if (fixture === 'member-routed-count') {
          await evaluate("click('detail')");
          changes.home = { ...await changedMembership(evaluate, 'home-rekey'), expected: 3 };
          await evaluate("click('home');click('gate')");
          changes.detail = { ...await changedMembership(evaluate, 'gate'), expected: 1 };
        }
        turns.at(-1).changes = changes;
        return turns;
      }, { fixture, counted: true, eager }));
    }
    return readings;
  }

  test('shared visit template skips covered collection rows on draft and counter turns', async () => {
    const readings = await sharedReadings();
    console.info('SHARED_MEMBERS=' + JSON.stringify(readings));
    expect(excessVisits(readings)).toEqual([]);
    expectChanges(readings, modes.length * sizes.length * 3);
    expect(readings.filter(({ draftDetail, counterDetail, detailCovered }) =>
      Math.max(draftDetail, counterDetail) > Number(detailCovered))).toEqual([]);
  }, 60000);

  async function routedReadings(eager = false) {
    const readings = await sharedReadings(eager, ['member-routed-count']);
    return readings.map(({ draftDetail, counterDetail, ...row }) => ({
      ...row, draft: row.draft + draftDetail, counter: row.counter + counterDetail,
    }));
  }

  test('a proven routed arm skips unrelated inputs and enumerates its changed membership', async () => {
    const readings = await routedReadings();
    console.info('ROUTED_MEMBERS=' + JSON.stringify(readings));
    expect(excessVisits(readings)).toEqual([]);
    expectChanges(readings, modes.length * sizes.length * 3);
  }, 60000);

  test('disabling covered enumeration fails the changed-input count in every selection', async () => {
    const ordinary = await readings('no-members');
    const shared = await sharedReadings('no-members');
    const routed = await routedReadings('no-members');
    const failures = changeFailures([...ordinary, ...shared, ...routed]);
    console.info('COVERED_CHANGED_INPUT_SEED=' + JSON.stringify(failures));
    expect(failures).toHaveLength(modes.length * sizes.length * (selections.length + 3 + 3));
    expect(failures.every(({ visits, expected }) => visits === 0 && expected > 0)).toBe(true);
  }, 60000);

  test('a whole-view reader exceeds the routed bound for each covered arm', async () => {
    const readings = await routedReadings('full-version');
    const violations = excessVisits(readings);
    expect(violations).toHaveLength(2 * readings.length);
    expect(readings.map(({ arm, size, draft, counter, detailCovered }) => {
      const expected = (arm === 'collection' ? 0 : size)
        + (arm === 'home' ? 0 : 3) + Number(detailCovered);
      return [draft - expected, counter - expected];
    })).toEqual(readings.map(() => [0, 0]));
    console.info('ROUTED_FULL_VERSION_SEED=' + JSON.stringify(violations));
  }, 60000);

  test('the whole-view version seed enumerates the shared collection under cover', async () => {
    const readings = await sharedReadings('full-version');
    const covered = readings.filter(({ arm }) => arm !== 'collection');
    const violations = excessVisits(readings);
    expect(violations).toHaveLength(2 * covered.length);
    expect(covered.map(({ draft, counter, mounted }) => [draft - mounted, counter - mounted]))
      .toEqual(covered.map(() => [0, 0]));
    console.info('SHARED_FULL_VERSION_SEED=' + JSON.stringify(violations));
  }, 60000);

  function countNameTests(source, seed) {
    const calling = 'const inputs=version(site,key,true);if(';
    source = once(source, calling, 'const inputs=compareNames(()=>version(site,key,true));if(');
    const grouped = [...source.matchAll(/(items\[\d+\]\[1\]) in (?:\$c\.)?(j\d+)(?=\?m\?)/g)];
    if (grouped.length) {
      expect(grouped).toHaveLength(1);
      const [[guard, entry, table]] = grouped;
      const declared = new RegExp('const ' + table + '=\\{__proto__:null,(.*?)\\};').exec(source);
      const names = [...declared[1].matchAll(/\[("[^"]+")\]:0/g)].map(match => match[1]);
      expect(names.length).toBeGreaterThan(1);
      return once(source, guard, seed
        ? '(' + names.map(name => `(nameTests+=selectingMembers,${entry}===${name})`).join('||') + ')'
        : '(nameTests+=selectingMembers,' + guard + ')');
    }
    const separate = [...source.matchAll(/items\[\d+\]\[1\]==="(?:arm\d+|zhome)"(?=\?m\?)/g)];
    for (const [guard] of separate) source = once(source, guard + '?m?', '(nameTests+=selectingMembers,' + guard + ')?m?');
    return source;
  }

  async function selectorReadings(seed = false) {
    const readings = [];
    for (const mode of modes) for (const arms of [3, 12]) for (const visits of [1, 6, 8]) {
      readings.push(await page(mode, 0, async evaluate => {
        for (let i = 1; i < visits; i++) {
          const arm = arms - 1 - (i % 2);
          await evaluate(`click('go-${arm}')`);
          expect(await evaluate('location.pathname')).toBe('/arm' + String(arm).padStart(2, '0'));
        }
        await evaluate("click('away')");
        expect(await evaluate(`[...document.querySelectorAll('[data-testid^="visit-"]')].filter(node=>node.closest('[inert]')).length`))
          .toBe(visits);
        const reading = await evaluate(`(()=>{nameTests=0;const start=performance.now();click('increment');
          return {mode:${JSON.stringify(mode)},arms:${arms},visits:${visits},tests:nameTests,ms:performance.now()-start};})()`);
        expect(await evaluate("get('count').textContent")).toBe('1');
        return reading;
      }, { fixture: 'member-selector-' + arms, mutate: source => countNameTests(source, seed) }));
    }
    return readings;
  }

  function selectorViolations(readings) {
    // Count all covered tests caused by a press with one distinct input set.
    return readings.filter(({ tests, visits }) => tests !== visits);
  }

  test('route names with equal membership inputs share a selector test', async () => {
    const readings = await selectorReadings();
    console.info('MEMBER_SELECTOR=' + JSON.stringify(readings));
    expect(selectorViolations(readings)).toEqual([]);
  }, 30000);

  test('repeating the name test for each arm exceeds the selector bound', async () => {
    const readings = await selectorReadings(true);
    console.info('MEMBER_SELECTOR_SEED=' + JSON.stringify(readings));
    expect(selectorViolations(readings)).toEqual(readings);
    expect(readings.every(({ tests, visits }) => tests > visits)).toBe(true);
  }, 30000);

  async function groupedGateReadings(seed = false) {
    const readings = [];
    for (const mode of modes) for (const arms of [3, 12]) for (const visits of [1, 8]) {
      readings.push(await page(mode, 0, async evaluate => {
        for (let i = 1; i < visits; i++) await evaluate(`click('go-${1 + i % 2}')`);
        await evaluate("click('away')");
        const mounted = await evaluate(`Array.from(document.querySelectorAll('[data-testid^="visit-"]'))
          .filter(node=>node.closest('[inert]')).map(node=>node.dataset.testid.slice(6)).sort()`);
        expect(mounted).toHaveLength(visits);
        const flip = () => evaluate(`(()=>{memberWalks=[];const start=performance.now();click('toggle');
          return {walks:memberWalks.sort(),ms:performance.now()-start};})()`);
        return { mode, arms, mounted, removed: await flip(), restored: await flip() };
      }, {
        fixture: 'member-selector-' + arms, counted: true, perVisit: true,
        mutate: source => seed ? once(source, '["zhome"]:0', '["wrong-name"]:0') : source,
      }));
    }
    return readings;
  }

  function groupWalks({ mounted, removed, restored }) {
    expect(removed.walks).toEqual(mounted.map(id => [id, 0]));
    expect(restored.walks).toEqual(mounted.map(id => [id, 1]));
  }

  test('each covered visit in a name group enumerates exactly its mounted rows on a changed gate', async () => {
    const readings = await groupedGateReadings();
    console.info('GROUPED_GATE=' + JSON.stringify(readings));
    readings.forEach(groupWalks);
  }, 30000);

  test('a wrong name in the group table misses the covered visit on a gate flip', async () => {
    const readings = await groupedGateReadings(true);
    console.info('GROUPED_GATE_SEED=' + JSON.stringify(readings));
    for (const reading of readings) {
      expect(() => groupWalks(reading)).toThrow();
      expect(reading.removed.walks).toEqual(reading.mounted.filter(id => id !== '0').map(id => [id, 0]));
      expect(reading.restored.walks).toEqual(reading.mounted.filter(id => id !== '0').map(id => [id, 1]));
    }
  }, 30000);

  async function ownedSlotReadings(seed = false) {
    const readings = [];
    for (const mode of modes) for (const size of [8, 64]) {
      readings.push(await page(mode, 0, async evaluate => {
        await evaluate("click('first');globalThis.firstRow=get('member-one-0');click('second')");
        expect(await evaluate(`[location.pathname,!!get('panel-one').closest('[inert]'),
          get('panel-one').querySelectorAll('[data-testid^=member-]').length,
          get('panel-two').querySelectorAll('[data-testid^=member-]').length]`))
          .toEqual(['/detail/two', true, size, size]);
        const reading = await evaluate(`(()=>{coveredVisits=0;memberWalks=[];const start=performance.now();
          click('toggle-two');return {visits:coveredVisits,walks:memberWalks,ms:performance.now()-start};})()`);
        expect(await evaluate("[location.pathname,!!get('member-two-0'),get('member-one-0')===firstRow]"))
          .toEqual(['/detail/two', false, true]);
        await evaluate("click('back')");
        expect(await evaluate(`[location.pathname,!!get('panel-one').closest('[inert]'),
          get('panel-one').querySelectorAll('[data-testid^=member-]').length]`))
          .toEqual(['/detail/one', false, size]);
        return { mode, size, ...reading };
      }, {
        fixture: 'member-owned-version-' + size, counted: true, perVisit: true,
        mutate: source => {
          if (!seed) return source;
          const read = source.match(/m\?\[bindingVersions\[\d+\](?=[,\]])/);
          expect(read).not.toBeNull();
          return once(source, read[0], 'm?[0');
        },
      }));
    }
    return readings;
  }

  function ownedWalk({ size, visits, walks }) {
    expect(visits).toBe(size);
    expect(walks).toEqual([['2', size]]);
  }

  test('an owned-slot write advances its declaration version for the other visit', async () => {
    const readings = await ownedSlotReadings();
    console.info('OWNED_DECLARATION=' + JSON.stringify(readings));
    readings.forEach(ownedWalk);
  }, 30000);

  test('omitting the owned-slot version from the covered reader misses its walk', async () => {
    const readings = await ownedSlotReadings(true);
    console.info('OWNED_DECLARATION_SEED=' + JSON.stringify(readings));
    for (const reading of readings) {
      expect(() => ownedWalk(reading)).toThrow();
      expect([reading.visits, reading.walks]).toEqual([0, []]);
    }
  }, 30000);

  async function refusedEqualReply(mode, seed = false) {
    return page(mode, 8, async evaluate => {
      await evaluate("click('search');globalThis.rejectEqual=true;click('reload')");
      await fixtureReady({ evaluate }, 'refused decoded reply', 'globalThis.equalIdentity!==undefined');
      return await evaluate('globalThis.equalIdentity');
    }, { fixture: 'member-equal', mutate: source => {
      source = once(source, 'entry.memberInputs=inputs;',
        `entry.memberInputs=inputs;
        if(globalThis.rejectEqual&&previous.includes(resources[0].value)===false&&inputs.includes(resources[0].value)){
          globalThis.rejectEqual=false;globalThis.rejectedMembership={entry,previous,inputs};
          throw Error('Refuse the equal decoded reply');
        }`);
      source = once(source, 'putBack(saved);forced.clear();', `putBack(saved);
        if(globalThis.rejectedMembership){
          const {entry,previous,inputs}=globalThis.rejectedMembership;
          globalThis.equalIdentity=[entry.memberInputs===previous,entry.memberInputs===inputs];
        }forced.clear();`);
      const undo = source.includes('cacheUndo?.push([Object.assign,entry,{memberInputs:previous}]);')
        ? 'cacheUndo?.push([Object.assign,entry,{memberInputs:previous}]);'
        : 'cacheUndo?.push(()=>entry.memberInputs=previous);';
      return seed ? once(source, undo, '') : source;
    } });
  }

  const collectionProjection = "Array.from(get('rows').children,n=>[n.dataset.testid,n.textContent])";

  async function changedCoveredInput(mode, seed = false) {
    return page(mode, 8, async evaluate => {
      await evaluate("click('detail');click('collection');globalThis.survivor=get('draft-local-1');survivor.value='retained';click('home')");
      await evaluate("click('refuse');click('guard')");
      const covered = await evaluate("get('draft-local-1')===survivor");
      await evaluate("click('collection')");
      return {
        state: [covered, ...await evaluate("[get('draft-local-1')===survivor,get('draft-local-1').value,!!get('row-0'),get('rows').children.length]")],
        projection: await evaluate(collectionProjection),
      };
    }, { fixture: 'member-draft-routed', mutate: source => seed ? once(source,
      'if(cacheUndo)for(const [undo,key,value]of cacheUndo.reverse())undo(key,value);',
      'if(cacheUndo)for(const [undo,key,value]of cacheUndo.reverse())undo(key,value);regionCache.clear();') : source });
  }

  for (const mode of modes) {
    test(mode + ' reveals the accepted guard change on the same surviving input after refusal', async () => {
      const retained = await changedCoveredInput(mode);
      expect(retained.state).toEqual([true, true, 'retained', false, 7]);
      expect((await changedCoveredInput(mode, true)).state).toEqual([false, false, '', false, 7]);
      await page(mode, 8, async evaluate => {
        expect(await evaluate("!!get('rows')")).toBe(false);
        await evaluate("click('guard');click('collection')");
        expect(await evaluate(collectionProjection)).toEqual(retained.projection);
      }, { fixture: 'member-draft-routed' });
    }, 30000);
  }

  for (const mode of modes) {
    test(mode + ' restores the accepted reference after refusing an equal decoded reply', async () => {
      expect(await refusedEqualReply(mode)).toEqual([true, false]);
      expect(await refusedEqualReply(mode, true)).toEqual([false, true]);
    }, 30000);
  }

  async function coveredReplies(evaluate, aborted) {
    const held = delayed = { requested: Promise.withResolvers(), reply: Promise.withResolvers() };
    await evaluate("globalThis.first=get('row-0');click('home');click('reload')");
    await held.requested.promise;
    rows = rows.slice(1);
    await evaluate("click('reload')");
    await fixtureReady({ evaluate }, 'shared resource reply', "get('loaded').textContent==='7'");
    expect(aborted).toEqual(['/rows/1']);
    held.reply.resolve([0]);
    await evaluate(frames);
    expect(await evaluate("[location.pathname,first.isConnected,!!first.closest('[inert]')]")).toEqual(['/', true, true]);
    rows = [0, ...rows];
    await evaluate("click('reload')");
    await fixtureReady({ evaluate }, 'restored shared resource reply', "get('loaded').textContent==='8'");
    expect(requests).toBe(4);
    expect(await evaluate("[location.pathname,first.isConnected,!!first.closest('[inert]')]")).toEqual(['/', true, true]);
    await evaluate("click('collection')");
    expect(await evaluate("get('row-1')===second")).toBe(true);
    return evaluate("get('draft-0').value");
  }

  test('omitting only the resource input keeps the draft through two replies under cover', async () => {
    const drafts = [];
    for (const mode of modes) for (const fixture of ['member-shared', 'member-routed']) {
      drafts.push(await page(mode, 8, async (evaluate, send, aborted) => {
        await evaluate("click('collection');globalThis.second=get('row-1');get('draft-0').focus()");
        await send('Input.insertText', { text: 'pending draft' });
        expect(await evaluate("get('draft-0').value")).toBe('pending draft');
        return coveredReplies(evaluate, aborted);
      }, { fixture, mutate: source => once(source, 'm?[resources[0].value,', 'm?[') }));
    }
    console.info('COVERED_RESOURCE_INPUT_SEED=' + JSON.stringify(drafts));
    expect(drafts).toEqual(Array(4).fill('pending draft'));
  }, 30000);

  async function refusedDetail(mode, mutate) {
    return page(mode, 8, async (evaluate, send) => {
      await evaluate("click('detail');globalThis.field=get('draft--1');field.focus()");
      await send('Input.insertText', { text: 'covered draft' });
      expect(await evaluate("get('draft--1').value")).toBe('covered draft');
      await evaluate("click('home');click('refuse')");
      if (mode === 'dev') expect(await evaluate('document.body.exact.verdict')).toBe('CommitRefused');
      expect(await evaluate("get('draft--1').value")).toBe('covered draft');
      await evaluate("click('increment')");
      expect(await evaluate("get('count').textContent")).toBe('1');
      const [covered, sameCovered] = await evaluate("[get('draft--1')?.value ?? null,get('draft--1')===field]");
      await evaluate("click('detail')");
      const [path, draft, sameReopened] = await evaluate("[location.pathname,get('draft--1')?.value,get('draft--1')===field]");
      return { draft: [covered, [path, draft]], nodes: [sameCovered, sameReopened] };
    }, { fixture: 'member-routed', mutate });
  }

  const retainedDraft = { draft: ['covered draft', ['/detail', 'covered draft']], nodes: [true, true] };
  for (const mode of modes) {
    test(mode + ' retains the draft across refusal and later covered publication', async () => {
      expect(await refusedDetail(mode)).toEqual(retainedDraft);
    }, 30000);
  }
  test('clearing retained regions on refusal fails the same draft and node check', async () => {
    const rollback = 'if(cacheUndo)for(const [undo,key,value]of cacheUndo.reverse())undo(key,value);';
    const result = await refusedDetail('release', source => once(source, rollback, rollback + 'regionCache.clear();'));
    console.info('COVERED_REFUSAL_SEED=' + JSON.stringify(result));
    expect(result).toEqual({ draft: [null, ['/detail', '']], nodes: [false, false] });
  }, 30000);

  async function rollbackReadings(seed) {
    const readings = [];
    const fixtures = seed ? ['member-routed'] :
      ['member-routed', 'member-shared-scroller', 'member-shared-window', 'member-deep-stack'];
    for (const fixture of fixtures) for (const size of [8, 64]) {
      readings.push(await page('dev', size, async evaluate => {
        const tabs = fixture === 'member-routed' || fixture === 'member-shared-scroller';
        await evaluate(`click('collection');click('detail');${tabs ? "click('home');" : ''}coveredVisits=0;click('refuse')`);
        expect(await evaluate('document.body.exact.verdict')).toBe('CommitRefused');
        const work = await evaluate('rollbackWork');
        return { fixture, size, ...work };
      }, {
        fixture,
        counted: true,
        mutate: source => once(source, 'for(const [undo,key,value]of cacheUndo.reverse())undo(key,value);',
          `{const start=performance.now(),writes=cacheUndo.length,preparedRows=coveredVisits;let work=0;
           ${seed ? 'for(const _ of bindingCache)work++;' : ''}
           for(const [undo,key,value]of cacheUndo.reverse()){work++;undo(key,value);}
           globalThis.rollbackWork={writes,work,preparedRows,retainedRows:coveredVisits-preparedRows,
             ms:performance.now()-start};}`),
      }));
    }
    return readings;
  }
  function excessRollback(readings) {
    return readings.filter(({ writes, work, retainedRows }) => work !== writes || retainedRows !== 0);
  }
  test('refusal undoes only prepared cache writes and visits zero retained rows', async () => {
    const readings = await rollbackReadings(false);
    console.info('COVERED_REFUSAL_WORK=' + JSON.stringify(readings));
    expect(excessRollback(readings)).toEqual([]);
  }, 30000);
  test('the same refusal bound rejects a scan of the retained binding cache', async () => {
    const readings = excessRollback(await rollbackReadings(true));
    console.info('COVERED_REFUSAL_WORK_SEED=' + JSON.stringify(readings));
    expect(readings.map(({ size }) => size)).toEqual([8, 64]);
    expect(readings.every(({ writes, work }) => work > writes)).toBe(true);
  }, 30000);

  for (const mode of modes) {
    for (const shape of ['routed', 'shared', 'deep-tab', 'deep-stack', 'deep-tabs-twice', 'shared-scroller', 'shared-window']) {
      test(mode + ' preserves native draft state after two refusals in ' + shape, async () => {
        const stack = shape === 'deep-stack' || shape === 'shared-window';
        await page(mode, 8, async (evaluate, send) => {
          await evaluate("click('collection')");
          await fixtureReady({ evaluate }, 'draft field', "!!get('draft-local-0')?.getClientRects().length");
          await evaluate(frames);
          await evaluate(`globalThis.field=get('draft-local-0');globalThis.check=get('draft-check-0');
            globalThis.scroller=get('draft-scroll-0');check.click();field.focus();`);
          await send('Input.insertText', { text: 'covered draft' });
          await evaluate("field.setSelectionRange(2,8,'backward');scroller.scrollTop=24");
          const draft = `[get('draft-local-0')===field, get('draft-check-0')===check,
            get('draft-scroll-0')===scroller,field.value,field.selectionStart,field.selectionEnd,
            field.selectionDirection,scroller.scrollTop,check.checked]`;
          const wanted = [true, true, true, 'covered draft', 2, 8, 'backward', 24, true];
          expect(await evaluate(draft)).toEqual(wanted);
          await evaluate(`click('${stack ? 'detail' : 'home'}')`);
          await evaluate(frames);
          expect(await evaluate("!!field.closest('[inert]')")).toBe(true);
          const focus = await evaluate("navigation.entries().findLast(e=>new URL(e.url).pathname==='/collection').getState().focus");
          expect(focus?.length).toBeGreaterThan(0);
          for (let i = 0; i < 2; i++) {
            await evaluate("click('refuse')");
            if (mode === 'dev') expect(await evaluate('document.body.exact.verdict')).toBe('CommitRefused');
            expect(await evaluate(draft)).toEqual(wanted);
          }
          await evaluate("click('increment');click('increment')");
          expect(await evaluate("[get('count').textContent,!!field.closest('[inert]')]")).toEqual(['2', true]);
          expect(await evaluate(draft)).toEqual(wanted);
          expect(await evaluate("navigation.entries().findLast(e=>new URL(e.url).pathname==='/collection').getState().focus")).toEqual(focus);
          await evaluate(`click('${stack ? 'home' : 'collection'}')`);
          await fixtureReady({ evaluate }, 'revealed draft', "location.pathname==='/collection' && !field.closest('[inert]')");
          expect(await evaluate(draft)).toEqual(wanted);
          expect(await evaluate("get('literal').textContent")).toBe('/*cache.accept*/');
        }, { fixture: 'member-draft-' + shape });
      }, 30000);
    }

    test(mode + ' lands a held reply after refusal and preserves an uncontrolled field', async () => {
      await page(mode, 8, async (evaluate, send, aborted) => {
        await evaluate("click('collection');globalThis.field=get('draft-local-1');field.focus()");
        await send('Input.insertText', { text: 'uncontrolled draft' });
        const held = delayed = { requested: Promise.withResolvers(), reply: Promise.withResolvers() };
        await evaluate("click('home');click('reload')");
        await held.requested.promise;
        await evaluate("click('refuse')");
        if (mode === 'dev') expect(await evaluate('document.body.exact.verdict')).toBe('CommitRefused');
        expect(await evaluate("[get('status').textContent,get('draft-local-1')===field,field.value]"))
          .toEqual(['pending', true, 'uncontrolled draft']);
        held.reply.resolve([...rows, 8]);
        await fixtureReady({ evaluate }, 'reply after refusal', "get('loaded').textContent==='9'");
        expect(requests).toBe(2);
        expect(aborted).toEqual([]);
        expect(await evaluate("[!!field.closest('[inert]'),get('draft-local-1')===field,field.value]"))
          .toEqual([true, true, 'uncontrolled draft']);
        await evaluate("click('collection')");
        expect(await evaluate("[location.pathname,!!get('row-8'),get('draft-local-1')===field,field.value]"))
          .toEqual(['/collection', true, true, 'uncontrolled draft']);
        await evaluate("click('home');click('refuse');click('remove')");
        expect(await evaluate("[location.pathname,!!field.closest('[inert]'),get('draft-local-1')===field,field.value]"))
          .toEqual(['/', true, true, 'uncontrolled draft']);
        await evaluate("click('collection')");
        expect(await evaluate("[location.pathname,!!get('row-0'),!!get('row-8'),get('draft-local-1')===field,field.value]"))
          .toEqual(['/collection', false, true, true, 'uncontrolled draft']);
      }, { fixture: 'member-draft-routed' });
    }, 30000);

    test(mode + ' restores prepared scalar leaves on refusal under cover', async () => {
      await page(mode, 8, async (evaluate, send) => {
        await evaluate("click('detail');click('collection');get('query').focus()");
        await send('Input.insertText', { text: 'accepted' });
        expect(await evaluate("get('pane-draft').textContent")).toBe('accepted');
        await evaluate("globalThis.leaf=get('pane-draft');click('home');globalThis.refuseLeaf=true;click('refuse')");
        if (mode === 'dev') expect(await evaluate('document.body.exact.verdict')).toBe('CommitRefused');
        expect(await evaluate("[get('query').value,get('pane-draft')===leaf,leaf.textContent]"))
          .toEqual(['accepted', true, 'accepted']);
        await evaluate("click('increment');click('collection')");
        expect(await evaluate("[get('pane-draft')===leaf,leaf.textContent]")).toEqual([true, 'accepted']);
        await evaluate("get('query').focus();get('query').select()");
        await send('Input.insertText', { text: 'later' });
        expect(await evaluate("[get('pane-draft')===leaf,leaf.textContent]")).toEqual([true, 'later']);
      }, { fixture: 'member-draft-leaf', mutate: source => {
        expect(source).toContain('function leafPrepare(');
        const prepare = 'prepared=leafPrepare(saved.slots,view);';
        return once(source, prepare, prepare +
          "if(globalThis.refuseLeaf){globalThis.refuseLeaf=false;throw Error('Refuse after scalar preparation');}");
      } });
    }, 30000);

    for (const shape of ['tab', 'stack', 'tabs-twice', 'second-test']) {
      test(mode + ' retires rows under a deeper route-name test (' + shape + ')', async () => {
        await page(mode, 8, async (evaluate, send) => {
          await evaluate("click('collection');get('draft-0').focus()");
          await send('Input.insertText', { text: 'covered draft' });
          expect(await evaluate("get('draft-0').value")).toBe('covered draft');
          const stack = shape === 'stack';
          await evaluate(`click('${stack ? 'detail' : 'home'}')`);
          expect(await evaluate("!!get('draft-0').closest('[inert]')")).toBe(true);
          await evaluate("click('remove');click('remove')");
          expect(await evaluate("[errors.length,!!get('draft-0').closest('[inert]')]")).toEqual([0, true]);
          await evaluate(`click('${stack ? 'home' : 'collection'}')`);
          expect(await evaluate("[location.pathname,get('draft-0').value,!!get('draft-0').closest('[inert]')]"))
            .toEqual(['/collection', '', false]);
        }, { fixture: 'member-deep-' + shape });
      }, 30000);
    }
    for (const fixture of ['member-shared', 'member-routed']) {
      test(mode + ' ' + fixture + ' reconciles filter, keys, guard, replies and aborts', async () => {
        const live = await page(mode, 8, async (evaluate, send, aborted) => {
          await evaluate("click('collection');globalThis.first=get('row-0');globalThis.second=get('row-1');get('draft-0').focus()");
          await send('Input.insertText', { text: 'edited' });
          expect(await evaluate("get('draft-0').value")).toBe('edited');
          await evaluate("click('home');click('remove');click('remove');click('collection')");
          expect(await evaluate("[get('draft-0').value,get('row-1')===second]")).toEqual(['', true]);
          await evaluate("first=get('row-0');click('home');click('rekey');click('collection')");
          expect(await evaluate("[get('row-0')!==first,get('row-1')===second]")).toEqual([true, true]);
          await evaluate("click('home');click('guard');click('collection')");
          expect(await evaluate("!!get('row-0')")).toBe(false);
          await evaluate("click('home');click('guard');click('collection');get('draft-0').focus()");
          await send('Input.insertText', { text: 'edited again' });
          expect(await evaluate("get('draft-0').value")).toBe('edited again');
          expect(await coveredReplies(evaluate, aborted)).toBe('');
          return evaluate("[...get('rows').children].map(row=>[row.dataset.testid,row.firstElementChild.value])");
        }, { fixture });
        const cold = await page(mode, 8, async evaluate => {
          await evaluate("click('collection')");
          return evaluate("[...get('rows').children].map(row=>[row.dataset.testid,row.firstElementChild.value])");
        }, { fixture });
        expect(live).toEqual(cold);
      }, 30000);
    }

    test(mode + ' shared collection retires drafts when its covered viewport window shrinks', async () => {
      await page(mode, 8, async (evaluate, send) => {
        await evaluate("click('collection')");
        await fixtureReady({ evaluate }, 'initial shared window', "!!get('draft-7')");
        await evaluate("globalThis.last=get('row-7');get('draft-7').focus()");
        await send('Input.insertText', { text: 'tall' });
        expect(await evaluate("get('draft-7').value")).toBe('tall');
        await evaluate("click('detail')");
        for (const [height, observation] of [[500, 'short'], [700, 'tall']]) {
          await resize(send, height);
          await fixtureReady({ evaluate }, 'covered shared window', `get('height').textContent==='${observation}'`);
          expect(await evaluate("last.isConnected&&!!last.closest('[inert]')")).toBe(true);
        }
        await evaluate("click('collection')");
        expect(await evaluate("[get('rows').children.length,get('draft-7').value]")).toEqual([8, '']);
      }, { fixture: 'member-shared-window' });
    }, 30000);

    for (const fixture of ['member-shared', 'member-routed']) {
      test(mode + ' ' + fixture + ' reads owned state under cover, refuses an invalid guard body and retires removed children', async () => {
        await page(mode, 8, async (evaluate, send) => {
          await evaluate("click('detail');click('toggle');click('home');coveredDetail=0;click('gate')");
          expect(await evaluate("[location.pathname,coveredDetail]")).toEqual(['/', 1]);
          await evaluate("click('detail')");
          expect(await evaluate("!!get('draft--1')")).toBe(true);
          await evaluate("get('draft--1').focus()");
          await send('Input.insertText', { text: 'retained' });
          expect(await evaluate("get('draft--1').value")).toBe('retained');
          await evaluate("click('home');click('refuse')");
          if (mode === 'dev') expect(await evaluate('document.body.exact.verdict')).toBe('CommitRefused');
          await evaluate("click('detail')");
          expect(await evaluate("[location.pathname,get('draft--1').value]")).toEqual(['/detail', 'retained']);
          await evaluate("click('home');click('gate');click('gate');click('detail')");
          expect(await evaluate("get('draft--1').value")).toBe('');
        }, { fixture, counted: true });
      }, 30000);
    }

    test.each([8, 128])(mode + ' reconciles filters, keys, guards and real resource replies on uncover, %i rows', async size => {
      const live = await page(mode, size, async evaluate => {
        await evaluate(`globalThis.firstRow=get('row-0');globalThis.secondRow=get('row-1');click('search');click('remove');click('home');`);
        expect(await evaluate(`[!!get('row-0'),get('row-1')===secondRow,firstRow.isConnected]`)).toEqual([false, true, false]);
        await evaluate(`firstRow.click();click('search');click('restore');click('home');`);
        expect(await evaluate(`[get('presses').textContent,!!get('row-0'),get('row-0')===firstRow]`)).toEqual(['0', true, false]);
        await evaluate(`firstRow=get('row-0');click('search');click('rekey');click('home');`);
        expect(await evaluate(`[!!get('row-0'),get('row-0')===firstRow,get('row-1')===secondRow]`)).toEqual([true, false, true]);
        await evaluate(`click('search');click('guard');click('home');`);
        expect(await evaluate(`!!get('row-0')`)).toBe(false);
        await evaluate(`click('search');click('guard');click('home');`);
        expect(await evaluate(`!!get('row-0')`)).toBe(true);
        rows = rows.slice(1, 8);
        await evaluate(`globalThis.prefixChecks=0;
          const starts=String.prototype.startsWith;
          String.prototype.startsWith=function(...args){prefixChecks++;return starts.apply(this,args)};`);
        await evaluate(`firstRow=get('row-0');click('search');click('reload');`);
        await fixtureReady({ evaluate }, 'covered resource reply', `get('loaded')?.textContent==='7'`);
        expect(requests).toBe(2);
        expect(await evaluate('prefixChecks')).toBeLessThan(size * 64);
        await evaluate('String.prototype.startsWith=starts');
        expect(await evaluate(`[firstRow.isConnected,!!firstRow.closest('[inert]')]`)).toEqual([true, true]);
        await evaluate(`click('home');firstRow.click();`);
        expect(await evaluate(`[location.pathname,!!get('row-0'),firstRow.isConnected,get('presses').textContent,get('row-1')===secondRow]`))
          .toEqual(['/', false, false, '0', true]);
        await evaluate(`click('row-1')`);
        expect(await evaluate(`get('presses').textContent`)).toBe('1');
        return evaluate(`get('rows').textContent`);
      });
      const cold = await page(mode, 7, evaluate => evaluate(`get('rows').textContent`), { first: 1 });
      expect(live).toBe(cold);
    }, 30000);

    test(mode + ' leaves covered membership intact after refusal and abort', async () => {
      await page(mode, 8, async (evaluate, _send, aborted) => {
        await evaluate(`globalThis.firstRow=get('row-0');click('search');click('refuse');`);
        if (mode === 'dev') expect(await evaluate('document.body.exact.verdict')).toBe('CommitRefused');
        await evaluate(`click('home')`);
        expect(await evaluate(`[get('rows').children.length,get('row-0')===firstRow]`)).toEqual([8, true]);
        delayed = { requested: Promise.withResolvers(), reply: Promise.withResolvers() };
        await evaluate(`click('search');click('reload');`);
        await delayed.requested.promise;
        rows = rows.slice(0, 7);
        await evaluate(`click('reload')`);
        await fixtureReady({ evaluate }, 'settled replacement reply', `get('loaded')?.textContent==='7'`);
        expect(aborted).toEqual(['/rows/1']);
        expect(requests).toBe(3);
        delayed.reply.resolve();
        await evaluate(frames);
        await evaluate(`click('home')`);
        expect(await evaluate(`[get('rows').children.length,get('row-0')===firstRow,!!get('row-7')]`)).toEqual([7, true, false]);
      });
    }, 30000);

    test(mode + ' reconciles a covered height-dependent row window after native resize', async () => {
      await page(mode, 8, async (evaluate, send) => {
        expect(await evaluate(`get('rows').children.length`)).toBe(8);
        await evaluate(`globalThis.firstRow=get('row-0');click('search');`);
        await send('Emulation.setDeviceMetricsOverride', { width: 800, height: 500, mobile: false, deviceScaleFactor: 1 });
        await fixtureReady({ evaluate }, 'height observation', `get('height')?.textContent==='short' || errors.length>0`);
        expect(await evaluate('errors')).toEqual([]);
        await evaluate(`click('home')`);
        await fixtureReady({ evaluate }, 'uncovered window', `!get('rows')?.closest('[inert]')`);
        expect(await evaluate(`[get('rows').children.length,get('row-0')===firstRow,!!get('row-1')]`)).toEqual([1, true, false]);
      }, { fixture: 'member-window' });
    }, 30000);
  }
});
