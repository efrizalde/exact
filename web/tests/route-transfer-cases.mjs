import assert from 'node:assert/strict';
import {test} from 'bun:test';
import {suiteBrowser} from '../../tools/browser/launch.mjs';

export function transferCases({records, recordDeparture, source, redirectSource, variant, drive, serve, eventually, replaceOnce, engines, release}) {
  async function wrongPress(engine, wrong, seed) {
    const site = release();
    const start = performance.now();
    const errors = engine === 'webkit' && wrong === 2 ? ['Cannot load script due to integrity mismatch'] : [];
    await drive(engine, site, async ({page, open, requested, ended, arrived}) => {
      page.setDefaultTimeout(3000);
      await page.getByTestId('increment').click();
      const before = await records(page);
      await page.evaluate(() => {
        self.refusal = null;
        navigation.addEventListener('navigateerror', event => { self.refusal = event.message; });
      });
      await open.hover();
      await page.mouse.down();
      await eventually(ended, 'the invalid 200 finishes during the press');
      await page.mouse.up();
      await eventually(() => requested().length === 2, 'the same click requests a fresh body after the invalid press');
      if (wrong === 2) {
        await eventually(() => page.evaluate(() => self.refusal !== null), 'the second invalid body refuses the click');
        await eventually(() => new URL(page.url()).pathname === '/', 'the invalid body restores the cold address');
        recordDeparture(before, await records(page));
        await page.evaluate(() => document.querySelector('[data-testid=increment]').click());
        await page.evaluate(() => document.querySelector('[data-testid=open]').click());
      }
      await arrived();
      assert.equal(await page.getByTestId('count').textContent(), String(wrong));
      assert.deepEqual(requested().map(row => row.status), Array(wrong + 1).fill(200));
      console.info('WRONG_PRESS_WORK', JSON.stringify({engine, wrong, requests:requested().length, ms:performance.now()-start}));
    }, {policy:'uncacheable', seed, errors, reply(row, transfers) {
      if (row.path === site.regions.templates.item && transfers.filter(r => r.path === row.path).length <= wrong) {
        return new Response(wrong === 1 ? '<html>Sign in</html>' : 'void 0', {
          headers:{'content-type':wrong === 1 ? 'text/html' : 'text/javascript', 'cache-control':'no-store'},
        });
      }
    }});
  }

  // A module load cannot be retried or aborted by URL. A press that would join one held for an
  // earlier, unfinished navigation is left to the browser as a document load; any other press
  // navigates in place. The held load ending late changes nothing either page shows.
  async function hungPress(engine, {elsewhere = false, seed} = {}) {
    const site = release(), held = Promise.withResolvers();
    const shown = page => page.evaluate(() => ({url: location.pathname + location.search,
      text: document.body.innerText, marker: self.marker ?? null, arrivals: self.arrivals ?? null,
      navigations: self.navigations ?? null,
      entries: navigation.entries().map(entry => [new URL(entry.url).pathname + new URL(entry.url).search, entry.getState()])}));
    try {
      await drive(engine, site, async ({page, arrived, requested, transfers, responses}) => {
        const before = await records(page);
        await page.mouse.down();
        await eventually(() => requested().length === 1, 'the press reaches the held response');
        await page.mouse.up();
        await eventually(() => transfers.some(row => row.path === site.regions.continuation), 'the first click is pending');
        assert.equal(requested().length, 1);
        assert.equal(await page.evaluate(() => location.pathname), '/items/one');
        recordDeparture(before, await records(page));
        await page.evaluate(() => {
          self.marker = 'same document';
          self.arrivals = 0;
          navigation.addEventListener('navigatesuccess', () => self.arrivals++);
        });
        if (elsewhere) {
          await page.evaluate(() => {
            const a = Object.assign(document.createElement('a'), {href: '/', textContent: 'Elsewhere'});
            a.dataset.testid = 'elsewhere';
            document.body.prepend(a);
          });
          await page.getByTestId('elsewhere').click();
          await eventually(() => page.evaluate(() => self.arrivals === 1 && !navigation.transition),
            'the press elsewhere arrives while the first body is held');
          assert.equal((await shown(page)).url, '/');
          assert.equal((await shown(page)).marker, 'same document', 'the press elsewhere navigates in place');
          await page.getByTestId('increment').click();
          assert.equal(await page.getByTestId('count').textContent(), '1', 'the page the press elsewhere produced runs');
        } else {
          const documents = responses.length;
          await page.mouse.down();
          await page.mouse.up();
          await arrived().catch(() => assert.fail('the second click arrives while the first body is held'));
          const loaded = responses.slice(documents).map(([path]) => path);
          assert.ok(loaded.includes(new URL(page.url()).pathname), 'the second click loads the destination document');
          assert.equal((await shown(page)).marker, null, 'the second click is a document load');
        }
        await page.evaluate(() => {
          self.navigations = 0;
          navigation.addEventListener('navigate', () => self.navigations++);
        });
        const arrival = await shown(page);
        held.resolve();
        await page.waitForTimeout(300);
        assert.deepEqual(await shown(page), arrival, 'the held load ending late changes nothing');
      }, {policy:'uncacheable', seed, reply(row, transfers) {
        if (row.path !== site.regions.templates.item || transfers.find(r => r.path === row.path) !== row) return;
        return new Response(new ReadableStream({async start(controller) {
          controller.enqueue(new Uint8Array([32]));
          await held.promise;
          controller.close();
        }}), {headers:{'cache-control':'no-store', 'content-type':'text/javascript'}});
      }});
    } finally { held.resolve(); }
  }

  for (const engine of engines) {
    for (const wrong of [1, 2]) {
      test(`${engine} replaces an invalid pressed 200/${wrong}`, () => wrongPress(engine, wrong), 15000);
    }
    test(`${engine} a second click on a held destination loads its document at once`, () => hungPress(engine), 15000);
    test(`${engine} a press elsewhere while a load is held navigates in place`, () => hungPress(engine, {elsewhere: true}), 15000);
  }

  test('the held-load check refuses a loader that joins the pending load', () =>
    assert.rejects(() => hungPress('chromium', {seed: {press: html => replaceOnce(html,
      'if(!name||!resume&&need.some(([,p])=>held.has(p)))return;', 'if(!name)return;')}}),
    /the second click arrives while the first body is held/), 15000);

  test('the invalid 200 check refuses a seed that keeps the invalid body', () =>
    assert.rejects(() => wrongPress('chromium', 1, {press: html => replaceOnce(html,
      'w.catch(()=>name[2]=0)', 'name[2]=w.catch(()=>({}))')}),
    /the same click requests a fresh body after the invalid press/), 15000);

  const visitTimerSource = source
    .replace('  item "/items/:id"', '    item "/items/:id"')
    .replace('  state count = 0', `  state count = 0
  state visitTicks = 0
  state paramTicks = 0
  state slotTicks = 0
  action visitTick
    visitTicks = visitTicks + 1
  action paramTick
    paramTicks = paramTicks + 1
  action slotTick
    slotTicks = slotTicks + 1
  task visitTimer when true key=top(nav).id
    after(40, visitTick)
  task paramTimer when true key=top(nav).params.id
    after(40, paramTick)
  task slotTimer when true key=count
    after(40, slotTick)`)
    .replace('      text "End" height=1800', `      text visitTicks.toString() testId="visit-ticks"
      text paramTicks.toString() testId="param-ticks"
      text slotTicks.toString() testId="slot-ticks"`);

  async function childTimerKeys(site, {entry = '/items/7', next = '/', seed} = {}) {
    const browser = await suiteBrowser('chromium');
    try {
      await serve(site, async origin => {
        const page = await browser.newPage();
        const read = () => page.evaluate(() => ['visit', 'param', 'slot'].map(key =>
          Number(document.querySelector(`[data-testid=${key}-ticks]`)?.textContent)));
        await page.goto(new URL(entry, origin).href);
        await eventually(async () => (await read()).every(value => value === 1), 'all entry timers fire');
        await page.evaluate(() => document.querySelector('[data-testid=home]').click());
        await eventually(() => new URL(page.url()).pathname === next, 'the link reaches home');
        await eventually(async () => (await read())[1] === 2, 'home has a new parameter key');
        assert.deepEqual(await read(), [2, 2, 1], 'home has a fresh visit and parameter, and retains the spent slot key');
      }, {seed, seedPath:entry});
    } finally { await browser.close(); }
  }

  for (const development of [false, true]) {
    test(`a direct child maps carried timer keys into its continuation/${development ? 'development' : 'release'}`, () =>
      childTimerKeys(variant('visit-timers', visitTimerSource, development)), 15000);
  }
  test('the child timer check refuses the cold visit id as a continuation key', async () => {
    const site = variant('visit-timers-seed', visitTimerSource);
    const seed = code => replaceOnce(code, 'A[j].k=T[i].k===null?null:K[j]', 'A[j].k=T[i].k');
    await assert.rejects(() => childTimerKeys(site, {seed}), error =>
      error.code==='ERR_ASSERTION' && error.message.startsWith('home has a fresh visit'));
  }, 15000);

  for (const kind of ['literal child', 'tab root', 'not found']) {
    test(`a ${kind} maps the source timer keys before navigation`, () => {
      const reset = visitTimerSource
        .replace('key=top(nav).params.id', 'key=top(nav).name')
        .replace('path("item", "one")', 'path("item")');
      const path = kind==='not found' ? '/bad' : '/item';
      let code = reset.replace('/items/:id', '/item');
      if (kind==='tab root') {
        code = code.replace('  home "/"', '  tab home "/"').replace('    item "/item"', '  tab item "/item"');
      } else if (kind==='not found') {
        code = code.replace('component App', '  notfound render=build\n\ncomponent App')
          .replace('      if top(nav).name == "item"', '      if top(nav).name != "home"');
      }
      return childTimerKeys(variant('timer-shell', code), {entry:path});
    }, 15000);
  }

  for (const routes of [3, 24]) {
    test(`a carried URL alias requires no unrelated templates/${routes}`, async () => {
      const extra = Array.from({length:routes-3}, (_, i) => `  idle${i} "/idle/${i}" render=build\n`).join('');
      const site = variant('redirect-alias', redirectSource
        .replace('component App', extra + 'component App')
        .replace('    nav = go(nav, "/other")', '    let target = url\n    nav = go(nav, target)'));
      await drive('chromium', site, async ({page, transfers}) => {
        const start = performance.now();
        const result = await page.evaluate(async () => {
          const {committed, finished} = navigation.navigate('/items/one');
          committed.catch(() => {});
          return finished.then(() => location.pathname, error => error.message);
        });
        console.info('TEMPLATE_ALIAS_WORK', JSON.stringify({routes, requests:transfers.length, result, ms:performance.now()-start}));
        assert.equal(result, '/items/one', 'an unrelated transfer cannot refuse the link');
        assert.equal(transfers.length, 3, 'only the source, destination and continuation transfer');
      }, {reply: row => row.path === site.regions.templates.other ? new Response(null, {status:503}) : undefined});
    }, 15000);
  }

  const action = (code, body) => code.replace('    nav = go(nav, "/other")', body);
  const extraRoutes = count => Array.from({length:count-3}, (_, i) => `  idle${i} "/idle/${i}" render=build\n`).join('');
  const extended = (code, count) => code.replace('component App', extraRoutes(count) + 'component App');
  const bad = () => new Response(null, {status:503, headers:{'cache-control':'no-store'}});

  async function pressedRedirect(kind, routes, seed) {
    const code = (kind === 'demand' ? action(redirectSource, '    nav = go(nav, target)')
      .replace('  state count = 0', '  state count = 0\n  state target = "/other"') : redirectSource)
      .replace('          text "Open item"', '          text "Open item"\n        link href="/other" testId="warm-other"\n          text "Warm other"');
    const site = variant('pressed-redirect', extended(code, routes));
    const target = site.regions.templates.other;
    const start = performance.now();
    await drive('chromium', site, async ({page, open, transfers}) => {
      const key = page.getByTestId('warm-other');
      await key.hover();
      await page.evaluate(() => addEventListener('click', event => event.preventDefault(), {capture:true, once:true}));
      const finished = page.waitForEvent('requestfinished', {timeout:4000,
        predicate: request => new URL(request.url()).pathname === target});
      await key.click();
      await finished;
      await open.evaluate(anchor => anchor.click());
      await eventually(() => new URL(page.url()).pathname === '/other', 'the pressed redirect address paints');
      assert.equal(await page.getByTestId('other').textContent(), 'Other');
      assert.equal(transfers.filter(row => row.path === target).length, 1);
      assert.equal(transfers.length, 4);
      console.info('PRESSED_REDIRECT_WORK', JSON.stringify({kind, routes, requests:transfers.length, ms:performance.now()-start}));
    }, {policy:'uncacheable', seed, reply: (row, transfers) => row.path === target &&
      transfers.find(r => r.path === target) !== row ? bad() : undefined});
  }

  for (const routes of [3, 24]) {
    for (const kind of ['demand', 'hint']) {
      test(`a redirect ${kind} reuses a separately pressed address/${routes}`, () => pressedRedirect(kind, routes), 15000);
    }
  }
  test('the redirect check refuses a demand that bypasses the pressed address', () =>
    assert.rejects(() => pressedRedirect('demand', 3, {press: html => replaceOnce(html,
      'get=path=>hold(path,read(path,rows[path],e.signal))', "get=path=>import(path+'?bypass')")}),
    /the pressed redirect address paints/), 15000);

  test('a handler that leaves the router alone agrees cold, live and in development', async () => {
    const code = action(redirectSource, '    count = count + 1');
    for (const mode of ['development', 'live', 'cold']) {
      const site = variant('unwritten-router', code, mode === 'development');
      const observe = async page => page.evaluate(() => [location.pathname,
        document.querySelector('[data-testid=open]')?.textContent.trim(),
        document.querySelector('[data-testid=count]')?.textContent]);
      const check = async page => {
        await navigate(page, '/items/one');
        const result = await observe(page);
        console.info('UNWRITTEN_ROUTER', mode, JSON.stringify(result));
        assert.deepEqual(result, ['/items/one', 'Open item', '1'], mode);
      };
      if (mode !== 'live') await drive('chromium', site, async ({page}) => check(page));
      else {
        await drive('chromium', site, async ({page}) => {
          await navigate(page, '/items/one');
          await page.evaluate(() => navigation.back().finished.then(() => void 0));
          assert.equal(new URL(page.url()).pathname, '/');
          const count = Number(await page.getByTestId('count').textContent());
          await navigate(page, '/items/one');
          const result = await observe(page);
          console.info('UNWRITTEN_ROUTER', mode, JSON.stringify(result));
          assert.deepEqual(result, ['/items/one', 'Open item', String(count + 1)], mode);
        });
      }
    }
  }, 15000);

  for (const routes of [3, 24]) {
    test(`a failed redirect loads the linked document and the next attempt retries it/${routes}`, async () => {
      const code = action(redirectSource, '    nav = go(nav, target)').replace('  state count = 0',
        '  state count = 0\n  state target = "/other"');
      const site = variant('redirect-demand', extended(code, routes));
      const target = site.regions.templates.other;
      await drive('chromium', site, async ({page, transfers}) => {
        await page.getByTestId('increment').click();
        const before = await records(page);
        const start = performance.now();
        await fallback(page, '/items/one', 'item');
        recordDeparture(before, await records(page));
        await page.goto(new URL('/', page.url()).href);
        await page.getByTestId('increment').click();
        assert.equal(transfers.length, 4, 'one demand follows the first link’s three required transfers');
        await navigate(page, '/items/one');
        assert.equal(new URL(page.url()).pathname, '/other');
        assert.equal(await page.getByTestId('count').textContent(), '1');
        assert.deepEqual(transfers.filter(row => row.path === target).map(row => row.status), [503, 200]);
        assert.ok(transfers.every(row => [site.regions.templates.home, site.regions.templates.item, target, site.regions.continuation].includes(row.path)));
        console.info('TEMPLATE_DEMAND_WORK', JSON.stringify({routes, requests:transfers.length, ms:performance.now()-start}));
      }, {reply: (row, transfers) => row.path === target && transfers.filter(r => r.path === target).length === 1 ? bad() : undefined});
    }, 15000);
  }

  const staticHints = [
    ['local', action(redirectSource, '    let target = "/other"\n    nav = go(nav, target)')],
    ['constant function', 'fn redirectPath(id: string) -> string = "/other"\n\n' + action(redirectSource, '    nav = go(nav, redirectPath(url))')],
    ['branch join', action(redirectSource, '    nav = go(nav, count > 0 ? "/other" : "/")')],
  ];
  for (const [shape, code] of staticHints) {
    test(`a redirect hint follows its ${shape}`, async () => {
      const site = variant('redirect-hint', extended(code, 24));
      const held = Promise.withResolvers();
      try {
        await drive('chromium', site, async ({page, transfers}) => {
          await page.getByTestId('increment').click();
          const arrival = navigate(page, '/items/one');
          await eventually(() => transfers.some(row => row.path === site.regions.templates.other),
            'the named hint starts before the held clicked template finishes');
          held.resolve();
          await arrival;
          assert.equal(new URL(page.url()).pathname, '/other');
          assert.equal(transfers.length, 4);
        }, {reply: row => row.path === site.regions.templates.item ? held.promise : undefined});
      } finally { held.resolve(); }
    }, 15000);
  }

  test('an unevaluable hint stays optional and a needed hint is retried', async () => {
    const code = action(redirectSource, '    nav = go(nav, count > 0 ? "/other" : url)');
    const site = variant('redirect-optional', extended(code, 24));
    const target = site.regions.templates.other;
    await drive('chromium', site, async ({page, transfers}) => {
      assert.equal(await navigate(page, '/items/one'), '/items/one');
      assert.equal(await page.getByTestId('item').textContent(), 'Item');
      await page.getByTestId('increment').click();
      await navigate(page, '/');
      assert.equal(new URL(page.url()).pathname, '/other', 'the next handler demand retries the bad hint');
      assert.equal(await page.getByTestId('other').textContent(), 'Other');
      assert.equal(transfers.filter(row => row.path === target).length, 2);
      assert.equal(transfers.length, 5);
    }, {reply: (row, transfers) => row.path === target && transfers.filter(r => r.path === target).length === 1
      ? script('throw Error("Bad hint")') : undefined});
  }, 15000);
  const nested = redirectSource.replace('  item "/items/:id"', '    item "/items/:id"')
    .replace('  other "/other"', '    other "/other"');
  for (const [name, code, want] of [
    ['back', action(nested, '    nav = back(nav)'), '/'],
    ['select', action(redirectSource.replace('  home "/"', '  tab home "/"')
      .replace('  item "/items/:id"', '    item "/items/:id"').replace('  other "/other"', '  tab other "/other"'),
      '    nav = select(nav, name)').replace('  state count = 0', '  state count = 0\n  state name = "other"'), '/other'],
    ['map', action(nested, '    let routes = [url].map(address => go(nav, address))\n    nav = match routes.at(0) { case some(value) => value, case none => nav }'), '/items/one'],
  ]) {
    for (const dev of [false, true]) test(`a navigate ${name} stamps the selected route/${dev ? 'dev' : 'release'}`, async () => {
      const site = variant('navigate-shape', code, dev);
      await drive('chromium', site, async ({page, transfers}) => {
        assert.equal(await navigate(page, '/items/one'), want);
        assert.equal(await page.evaluate(() => navigation.currentEntry.getState().router.stack.at(-1)[2]), want);
        if (dev) return;
        const allowed = [site.regions.templates.item, site.regions.templates.home, site.regions.continuation];
        if (want==='/other') allowed.push(site.regions.templates.other);
        assert.deepEqual(transfers.map(row => row.path).sort(), allowed.sort());
      });
    }, 15000);
  }

  test('the redirect destination demands just one template on its next navigation', async () => {
    const code = action(nested, '    nav = top(nav).name == "home" ? go(nav, "/other") : replace(nav, target)')
      .replace('component App', '    later "/later" render=request\n\ncomponent App')
      .replace('  state count = 0', '  state count = 0\n  state target = "/later"')
      .replace('        text "Other" testId="other"', '        text "Other" testId="other"\n        link href="/items/one" testId="next"\n          text "Next"\n      if top(nav).name == "later"\n        text "Later" testId="later"');
    const site = variant('replace-hop', code);
    await drive('chromium', site, async ({page, transfers}) => {
      assert.equal(await navigate(page, '/items/one'), '/other');
      assert.equal(transfers.length, 4);
      await page.evaluate(() => document.querySelector('[data-testid=next]').click());
      await eventually(() => new URL(page.url()).pathname === '/later', 'the replacement reaches the second destination');
      assert.equal(await page.getByTestId('later').textContent(), 'Later');
      assert.deepEqual(transfers.slice(4).map(row => row.path), [site.regions.templates.later]);
    });
  }, 15000);

  test('a held required redirect reads the latest accepted cold slots once it arrives', async () => {
    const site = variant('redirect-held', action(redirectSource, '    nav = go(nav, target)\n    count = count + 1')
      .replace('  state count = 0', '  state count = 0\n  state target = "/other"'));
    const held = Promise.withResolvers(), demanded = Promise.withResolvers();
    const target = site.regions.templates.other;
    try {
      await drive('chromium', site, async ({page, transfers}) => {
        const before = await records(page);
        const arrived = navigate(page, '/items/one');
        await demanded.promise;
        recordDeparture(before, await records(page));
        await page.getByTestId('increment').click();
        assert.equal(await page.getByTestId('count').textContent(), '1');
        held.resolve();
        assert.equal(await arrived, '/other');
        assert.equal(await page.getByTestId('count').textContent(), '2');
        assert.equal(transfers.filter(row => row.path === target).length, 1);
      }, {policy:'uncacheable', reply: row => {
        if (row.path===target) { demanded.resolve(); return held.promise; }
      }});
    } finally { held.resolve(); }
  }, 15000);

  const withOther = source.replace('component App', '  other "/other" render=request\n\ncomponent App')
    .replace('      text "End" height=1800', '      if top(nav).name == "other"\n        text "Other" testId="other"');
  const timers = code => code.replace('  state count = 0', [
    '  state count = 0', '  state armed = false', '  state ticks = 0', '  action arm',
    '    armed = true', '  action tick', '    ticks = ticks + 1', '  task clock when armed', '    after(40, tick)',
  ].join('\n')).replace('      button press=increment', [
    '      button press=arm testId="arm"', '        text "Arm"', '      text ticks.toString() testId="ticks"',
    '      button press=increment',
  ].join('\n'));

  test('a thrown cold factory leaves the running source interactive', async () => {
    const site = variant('factory-cold', timers(withOther));
    const target = site.regions.templates.item;
    await drive('chromium', site, async ({page, transfers}) => {
      await page.getByTestId('arm').click();
      const before = await records(page);
      assert.ok((await navigate(page, '/items/one')).endsWith(target.slice(1)), 'the refused body names its template');
      await eventually(() => new URL(page.url()).pathname === '/', 'the failed factory restores the cold address');
      recordDeparture(before, await records(page));
      await page.getByTestId('increment').click();
      await page.evaluate(() => clockAdvance(40));
      const counts = await page.evaluate(() => ['count', 'ticks'].map(id =>
        document.querySelector(`[data-testid=${id}]`).textContent));
      assert.deepEqual(counts, ['1', '1'], 'a failed factory leaves both the button and the old deadline active');
      assert.equal(await navigate(page, '/items/one'), '/items/one');
      assert.equal(await page.getByTestId('count').textContent(), '1');
      assert.equal(transfers.filter(row => row.path === target).length, 2);
    }, {init: controlledClock, reply: (row, transfers) => row.path === target &&
      transfers.filter(r => r.path === target).length === 1 ? script('throw Error("Cold template threw")') : undefined});
  }, 15000);

  test('an invalid live factory falls back to a document and the next attempt requests the repaired body', async () => {
    const site = variant('factory-live', withOther);
    const target = site.regions.templates.other;
    await drive('chromium', site, async ({page, transfers}) => {
      assert.equal(await navigate(page, '/items/one'), '/items/one');
      const before = await records(page);
      await fallback(page, '/other', 'other');
      const states = await records(page);
      assert.equal(states.length, before.length + 1);
      assert.deepEqual(states.at(-2).router, before.at(-1).router);
      await page.goto(new URL('/', page.url()).href);
      assert.equal(await navigate(page, '/items/one'), '/items/one');
      assert.equal(await navigate(page, '/other'), '/other');
      assert.equal(await page.getByTestId('other').textContent(), 'Other');
      assert.equal(transfers.filter(row => row.path === target).length, 2);
    }, {reply: (row, transfers) => row.path === target &&
      transfers.filter(r => r.path === target).length === 1 ? script('void 0') : undefined});
  }, 15000);

  for (const development of [false, true]) {
    test(`a timer survives a refused first navigate turn/${development ? 'development' : 'release'}`, async () => {
      const site = variant('refused-clock', timers(action(redirectSource, '    nav = replace(nav, url)')), development);
      await drive('chromium', site, async ({page}) => {
        await page.getByTestId('arm').click();
        await page.evaluate(() => clockAdvance(20));
        await navigate(page, '/items/one');
        await page.getByTestId('open').waitFor();
        await page.evaluate(() => clockAdvance(39));
        assert.equal(await page.getByTestId('ticks').textContent(), '0');
        await page.evaluate(() => clockAdvance(40));
        assert.equal(await page.getByTestId('ticks').textContent(), '1', 'the carried one-shot fires without further input');
      }, {init: controlledClock});
    }, 15000);
  }

  test('a page with only a navigate handler still redirects in release', async () => {
    const code = redirectSource
      .replace('home "/" render=build', 'home "/" render=request')
      .replace('  state count = 0\n  action increment:\n    count = count + 1\n', '')
      .replace('      button press=increment testId="increment":\n        text count.toString() testId="count"\n', '');
    for (const development of [true, false]) {
      const site = variant('only-navigate', code, development);
      await drive('chromium', site, async ({page}) => {
        await page.evaluate(() => document.querySelector('[data-testid=open]').click());
        await eventually(() => new URL(page.url()).pathname === '/other', 'the redirect finishes');
        assert.equal(new URL(page.url()).pathname, '/other', development ? 'development route' : 'release route');
        assert.equal(await page.getByTestId('other').textContent(), 'Other');
      });
    }
  }, 15000);

  test('a dotted redirect requests the selected fallback template', async () => {
    const code = action(redirectSource, '    nav = go(nav, "/x/../other")')
      .replace('  item "/items/:id"', '    item "/items/:id"')
      .replace('  other "/other"', '    other "/other"')
      .replace('component App', '  notfound render=build\n\ncomponent App')
      .replace('      if top(nav).name == "other"', '      if top(nav).name == "notfound"\n        text "Missing" testId="missing"\n      if top(nav).name == "other"');
    const site = variant('redirect-dots', code);
    await drive('chromium', site, async ({page, transfers}) => {
      await navigate(page, '/items/one');
      assert.equal(await page.getByTestId('missing').textContent({timeout:800}), 'Missing');
      assert.equal(transfers.filter(row => row.path === site.regions.templates.notfound).length, 1);
      assert.equal(transfers.filter(row => row.path === site.regions.templates.other).length, 0);
    });
  }, 15000);

  async function changedClock(site, seed) {
    await drive('chromium', site, async ({page}) => {
      await page.getByTestId('arm').click();
      await page.evaluate(() => {
        clockAdvance(15);
        clockReplace(100000);
      });
      assert.equal(await navigate(page, '/items/one'), '/items/one');
      await page.evaluate(() => clockAdvance(100024));
      assert.equal(await page.getByTestId('ticks').textContent(), '0', 'the new clock waits for the remaining deadline');
      await page.evaluate(() => clockAdvance(100025));
      assert.equal(await page.getByTestId('ticks').textContent(), '1');
      await page.evaluate(() => clockAdvance(200000));
      assert.equal(await page.getByTestId('ticks').textContent(), '1', 'the rebased one-shot fires once');
    }, {init: controlledClock, seed});
  }
  test('a pending deadline is rebased onto the replacement clock', () =>
    changedClock(variant('clock-epoch', timers(withOther))), 15000);
  test('the replacement clock check refuses an absolute cold deadline', async () => {
    const site = variant('clock-epoch-seed', timers(withOther));
    const seed = code => replaceOnce(code, 'A[j].at=n+Math.max(0,T[i].at-from)', 'A[j].at=T[i].at');
    await assert.rejects(() => changedClock(site, seed), error =>
      error.code==='ERR_ASSERTION' && error.message.startsWith('the new clock waits'));
  }, 15000);

}

async function fallback(page, path, pane) {
  const loaded = page.waitForResponse(r => r.request().isNavigationRequest() && new URL(r.url()).pathname === path);
  await navigate(page, path);
  assert.equal((await loaded).status(), 200);
  await page.getByTestId(pane).waitFor();
}

export function navigate(page, path) {
  return page.evaluate(raw => {
    const {committed, finished} = navigation.navigate(raw);
    committed.catch(() => {});
    return finished.then(() => location.pathname, error => error.name==='AbortError' ? location.pathname : error.message);
  }, path);
}

function script(body) {
  return new Response(body, {headers:{'content-type':'text/javascript','cache-control':'no-store'}});
}

function controlledClock() {
  self.clockReplace = start => {
    let now = start, serial = 0;
    const pending = new Map();
    self.exactClock = {
      now: () => now,
      set(callback, delay) {
        pending.set(++serial, {callback, at:now+Math.max(0,delay)});
        return serial;
      },
      clear: id => pending.delete(id),
    };
    self.clockAdvance = target => {
      for (;;) {
        const next = [...pending].sort((a,b) => a[1].at-b[1].at)[0];
        if (!next || next[1].at > target) break;
        pending.delete(next[0]);
        now = next[1].at;
        next[1].callback();
      }
      now = target;
    };
  };
  self.clockReplace(0);
}
