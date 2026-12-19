// Routed data apps' documents share authenticated modules (LLP 1191 D2.3), run under the policy
// their build records in Chromium, Firefox and WebKit. A cold load fetches the shared runtime
// and its routes' modules at once and no other route's view; a navigation fetches a route's
// module when it first shows the route and never again. Nothing violates the policy before or
// after a reload, a tampered module never runs, text typed while the modules load is kept, a
// press held while the modules load sends what its fields held when it was pressed and keeps
// what it wrote into them, and a press held for a fetch that fails is refused while the next
// press fetches again and lands once (LLP 1177.022 I1, I2). A navigation waiting for its
// route's module is dropped when a Back or a later replace supersedes it. A cold entry reads
// its query as the monolithic publication does, and an app that only reads data splits and
// navigates the same way, drawing both branches of its item route and a home branch on a query
// that names a route. A stack view whose `notfound` screen the compiler wrote draws both
// branches of its item route from the item's module. The loader's manifest work is counted
// at 8, 64 and 512 units against LLP 1177.022 §4.3, and loaders that fetch twice or scan the
// manifest are refused.
import assert from 'node:assert/strict';
import {afterAll, beforeAll, test} from 'bun:test';
import {createHash} from 'node:crypto';
import {mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {policyOf, withPublicationHost} from './publication-host.mjs';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';

const root = resolve(import.meta.dir, '../../..');
const engines = {
  chromium: {},
  firefox: process.env.FIREFOX_BIN ? {executablePath: process.env.FIREFOX_BIN} : {},
  webkit: process.env.WEBKIT_BIN ? {executablePath: process.env.WEBKIT_BIN} : {},
};
const initial = [{id: 1, title: 'Groceries'}, {id: 2, title: 'Ideas'}];
let work, publisher;
const sites = {};

// Publishes `app` into the work directory: split (`deferred` null) or whole (false).
function publish(name, app, deferred = null) {
  const out = join(work, name);
  const run = Bun.spawnSync([publisher, 'route_loading_publication', '--ignored', '--exact', '--nocapture'], {
    cwd: root, env: {...process.env, EXACT_ROUTE_LOADING_ENVELOPE: '1',
      EXACT_ROUTE_LOADING_BUILD: JSON.stringify([join(root, app), out, false, deferred])},
  });
  assert.equal(run.exitCode, 0, run.stdout.toString() + run.stderr.toString());
  const line = run.stdout.toString().split('\n').find(l => l.startsWith('ROUTE_LOADING_ENVELOPE='));
  const envelope = line.slice('ROUTE_LOADING_ENVELOPE='.length);
  writeFileSync(out + '.json', envelope);
  return {out, regions: JSON.parse(envelope).result.regions};
}

beforeAll(async () => {
  const build = Bun.spawn(['cargo', 'test', '-p', 'exact-static-web', '--test', 'cold-entries', '--no-run', '--message-format=json'], {
    cwd: root, env: {...process.env, CARGO_INCREMENTAL: '0'}, stdout: 'pipe', stderr: 'inherit',
  });
  const messages = (await new Response(build.stdout).text()).trim().split('\n').map(line => JSON.parse(line));
  assert.equal(await build.exited, 0);
  publisher = messages.find(m => m.target?.name === 'cold-entries' && m.executable)?.executable;
  work = realpathSync(mkdtempSync(join(root, 'target/data-split-')));
  for (const [name, app] of [['notes', 'apps/notes'], ['routes', 'apps/web-fixture/routes'],
    ['read', 'web/tests/route-loading/read-routes'], ['stack', 'web/tests/route-loading/stack-routes']]) {
    sites[name] = publish(name, app);
    sites[name + 'Whole'] = publish(name + '-whole', app, false);
    assert.equal(sites[name].regions.data, true, name);
    assert.equal(sites[name + 'Whole'].regions, undefined, name);
  }
}, 300000);
afterAll(() => { if (work) rmSync(work, {force: true, recursive: true}); });

const json = body => ({json: body, headers: {'access-control-allow-origin': '*'}});

// Serves the notes origin; `saves` collects each PATCH body and `reads` each path read.
async function serveNotes(page, saves = [], reads = []) {
  const notes = structuredClone(initial);
  await page.route('https://notes.example/**', async route => {
    const {pathname} = new URL(route.request().url()), id = Number(pathname.split('/')[2]);
    if (route.request().method() === 'GET') reads.push(pathname);
    if (route.request().method() === 'PATCH') {
      const body = JSON.parse(route.request().postData());
      saves.push(body);
      const note = notes.find(n => n.id === id);
      note.title = body.title;
      return route.fulfill(json(note));
    }
    return route.fulfill(json(Number.isNaN(id) ? notes : notes.find(n => n.id === id)));
  });
}

// Serves the routed fixtures' origin: each item is titled by its id.
const serveItems = page => page.route('https://routes.example/**', route => {
  const id = new URL(route.request().url()).pathname.split('/')[2];
  return route.fulfill(json({id, title: 'Item ' + id}));
});

async function openPage(browser) {
  const page = await browser.newPage();
  await page.addInitScript(() => {
    window.violations = [];
    document.addEventListener('securitypolicyviolation', e => window.violations.push(e.violatedDirective + ' ' + e.blockedURI));
  });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  const modules = [];
  page.on('request', request => {
    const path = new URL(request.url()).pathname;
    if (path.startsWith('/regions/')) modules.push(path);
  });
  return {page, errors, modules};
}

const titled = (page, title) =>
  page.waitForFunction(title => document.querySelector('[data-testid=title]')?.value === title, title);
const texted = (page, id, text) =>
  page.waitForFunction(([id, text]) => document.querySelector(`[data-testid=${id}]`)?.textContent === text, [id, text]);
const sorted = paths => [...paths].sort();
const noViolations = async (page, when) => assert.deepEqual(await page.evaluate(() => window.violations), [], when);

// Serves the runtime as `edit` rewrites it, under an import map that authenticates the edit and
// a policy that names the edited map.
async function seedRuntime(page, {out, regions}, edit) {
  const original = readFileSync(join(out, regions.continuation.slice(1)), 'utf8');
  const seeded = edit(original);
  assert.notEqual(seeded, original, 'the seed changes the runtime');
  const integrity = text => 'sha256-' + createHash('sha256').update(text).digest('base64url');
  await page.route('**/*', async route => {
    const request = route.request();
    if (new URL(request.url()).pathname === regions.continuation)
      return route.fulfill({body: seeded, contentType: 'text/javascript'});
    if (request.resourceType() !== 'document') return route.fallback();
    const response = await route.fetch();
    const html = (await response.text()).replace(integrity(original), integrity(seeded));
    return route.fulfill({response, body: html, headers: {...response.headers(), 'content-security-policy': policyOf(html)}});
  });
}

// Serves each document as `edit` rewrites it, under a policy that names its edited scripts.
async function seedDocument(page, edit) {
  await page.route('**/*', async route => {
    if (route.request().resourceType() !== 'document') return route.fallback();
    const response = await route.fetch();
    const original = await response.text(), html = edit(original);
    assert.notEqual(html, original, 'the seed changes the document');
    return route.fulfill({response, body: html, headers: {...response.headers(), 'content-security-policy': policyOf(html)}});
  });
}
const replaceOnce = (text, anchor, by) => {
  assert.equal(text.split(anchor).length, 2, 'the seed has exactly one anchor: ' + anchor);
  return text.replace(anchor, by);
};

// Types into the detail's title while every module is held, then saves: what the field holds
// after activation and the titles saved. `seed` edits the page first.
async function typedEarly(browser, seed) {
  let reading;
  await withPublicationHost(sites.notes.out, async origin => {
    const {page, errors} = await openPage(browser);
    const saves = [], reads = [];
    await serveNotes(page, saves, reads);
    await seed?.(page);
    let release;
    const held = new Promise(resolve => { release = resolve; });
    // The held fetch falls back to the seed's handler, which serves the seeded runtime.
    await page.route('**/regions/**', async route => { await held; await route.fallback(); });
    // A held module fetch holds the load event in some engines.
    await page.goto(`${origin}notes/1`, {waitUntil: 'domcontentloaded'});
    await page.getByTestId('title').click();
    await page.keyboard.type('Typed early');
    release();
    // The activated page reads the note it shows.
    for (let wait = 0; wait < 200 && !reads.includes('/notes/1'); wait++) await page.waitForTimeout(50);
    assert.ok(reads.includes('/notes/1'), 'the page activated');
    await page.waitForTimeout(300);
    const value = await page.getByTestId('title').inputValue();
    await page.getByTestId('save').click();
    for (let wait = 0; wait < 40 && !saves.length; wait++) await page.waitForTimeout(50);
    await page.waitForTimeout(200);
    reading = {value, saved: saves.map(s => s.title), errors, seeded: await page.evaluate(() => self.regionSeeded === 1)};
    await page.close();
  });
  return reading;
}

// On a held detail, types `A`, presses Save, then changes the title to `B`, and releases the
// modules: the titles saved and what the field holds.
async function savedBetween(browser, seed) {
  let reading;
  await withPublicationHost(sites.notes.out, async origin => {
    const {page, errors} = await openPage(browser);
    const saves = [], reads = [];
    await serveNotes(page, saves, reads);
    await seed?.(page);
    let release;
    const held = new Promise(resolve => { release = resolve; });
    await page.route('**/regions/**', async route => { await held; await route.fallback(); });
    await page.goto(`${origin}notes/1`, {waitUntil: 'domcontentloaded'});
    await page.getByTestId('title').click();
    await page.keyboard.type('A');
    await page.getByTestId('save').click();
    await page.getByTestId('title').fill('B');
    release();
    for (let wait = 0; wait < 200 && !saves.length; wait++) await page.waitForTimeout(50);
    await page.waitForTimeout(500);
    reading = {saved: saves.map(s => s.title), value: await page.getByTestId('title').inputValue(), errors};
    await page.close();
  });
  return reading;
}

async function clickCounts(browser, seed) {
  await withPublicationHost(sites.read.out, async origin => {
    const {page, errors} = await openPage(browser);
    await seed?.(page);
    let release;
    const held = new Promise(resolve => { release = resolve; });
    await page.route('**/regions/**', async route => { await held; await route.fallback(); });
    await page.goto(origin, {waitUntil: 'domcontentloaded'});
    const button = page.getByTestId('clear');
    await button.dblclick();
    await button.press('Space');
    release();
    await page.waitForFunction(() => document.querySelector('[data-testid=clicks]').textContent.length === 3);
    await button.click();
    await button.press('Space');
    assert.deepEqual(errors, []);
    const counts = await page.getByTestId('clicks').textContent();
    assert.equal(counts, seed ? '00010' : '12010');
    await page.close();
  });
}

// On a held home, types `A` into the draft, presses Clear, then, when `next`, presses the
// destination field with no edit between, and releases the modules: what the draft holds after
// activation.
async function clearedEarly(browser, seed, next = false) {
  let reading;
  await withPublicationHost(sites.read.out, async origin => {
    const {page, errors} = await openPage(browser);
    await serveItems(page);
    await seed?.(page);
    let release;
    const held = new Promise(resolve => { release = resolve; });
    await page.route('**/regions/**', async route => { await held; await route.fallback(); });
    await page.goto(origin, {waitUntil: 'domcontentloaded'});
    await page.getByTestId('draft').click();
    await page.keyboard.type('A');
    await page.getByTestId('clear').click();
    if (next) await page.getByTestId('destination').click();
    await page.getByTestId('clear').evaluate(button =>
      button.addEventListener('click', () => { window.clearReplayed = true; }, {once: true}));
    release();
    await page.waitForFunction(() => window.clearReplayed);
    reading = {value: await page.getByTestId('draft').inputValue(), errors};
    await page.close();
  });
  return reading;
}

// From `/about`, pushes `/items/a` while the item module is held, replaces the URL with
// `/about?q=1` and then `/about`, and releases the module: where the page is, what it draws,
// and where Back goes. A retried push reads the destination when it runs, so the field holds
// `/items/a` again by then, without a press.
async function replacedWhileOpening(browser, seed) {
  let reading;
  const item = sites.read.regions.templates.item;
  await withPublicationHost(sites.read.out, async origin => {
    const {page, errors} = await openPage(browser);
    await serveItems(page);
    await seed?.(page);
    let release, asked;
    const held = new Promise(resolve => { release = resolve; });
    const fetching = new Promise(resolve => { asked = resolve; });
    await page.route(`**${item}`, async route => { asked(); await held; await route.fallback(); });
    await page.goto(origin);
    const to = async (url, button) => {
      await page.getByTestId('destination').fill(url);
      await page.getByTestId(button).click();
    };
    await to('/about', 'push');
    await page.waitForURL(`${origin}about`);
    await to('/items/a', 'push');
    await fetching;
    await to('/about?q=1', 'replaceTo');
    await page.waitForURL(`${origin}about?q=1`);
    await to('/about', 'replaceTo');
    await page.waitForURL(`${origin}about`);
    await page.getByTestId('destination').fill('/items/a');
    const loaded = page.waitForEvent('requestfinished', request => request.url().endsWith(item));
    release();
    await loaded;
    await page.waitForTimeout(500);
    const at = () => page.url().slice(origin.length);
    const url = at(), heading = await page.getByTestId('heading').textContent();
    await page.goBack();
    await page.waitForTimeout(300);
    reading = {url, heading, back: at(), errors};
    await page.close();
  });
  return reading;
}

// From `/about`, pushes `/items/a` while the item module is held, goes Back to `/`, and
// releases the module: where the page is, what it draws, and where Forward goes.
async function backWhileOpening(browser, seed) {
  let reading;
  const item = sites.read.regions.templates.item;
  await withPublicationHost(sites.read.out, async origin => {
    const {page, errors} = await openPage(browser);
    await serveItems(page);
    await seed?.(page);
    let release, asked;
    const held = new Promise(resolve => { release = resolve; });
    const fetching = new Promise(resolve => { asked = resolve; });
    await page.route(`**${item}`, async route => { asked(); await held; await route.fallback(); });
    await page.goto(origin);
    await page.getByTestId('destination').fill('/about');
    await page.getByTestId('push').click();
    await page.waitForURL(`${origin}about`);
    await page.getByTestId('destination').fill('/items/a');
    await page.getByTestId('push').click();
    await fetching;
    await page.goBack();
    await page.waitForURL(origin);
    const loaded = page.waitForEvent('requestfinished', request => request.url().endsWith(item));
    release();
    await loaded;
    await page.waitForTimeout(500);
    const at = () => page.url().slice(origin.length);
    const url = at(), heading = await page.getByTestId('heading').textContent();
    await page.goForward();
    await page.waitForTimeout(300);
    reading = {url, heading, forward: at(), errors};
    await page.close();
  });
  return reading;
}

// Opens the read-only item, presses Increment while the first fetch of `module` is held and
// then refused, and presses again: the count each press leaves and the fetches of `module`.
async function heldPress(browser, module, seed) {
  let reading;
  await withPublicationHost(sites.read.out, async origin => {
    const {page, modules, errors} = await openPage(browser);
    await serveItems(page);
    await seed?.(page);
    let pressed;
    const press = new Promise(resolve => { pressed = resolve; });
    let fetches = 0;
    await page.route(`**${module}`, async route => {
      if (fetches++ > 0) return route.continue();
      await press;
      return route.abort();
    });
    const failed = page.waitForEvent('requestfailed', request => request.url().endsWith(module));
    await page.goto(`${origin}items/a`, {waitUntil: 'domcontentloaded'});
    await page.getByTestId('increment').click();
    pressed();
    await failed;
    await page.waitForTimeout(200);
    const refused = await page.getByTestId('count').textContent();
    await page.getByTestId('increment').click();
    await page.waitForFunction(() => document.querySelector('[data-testid=count]')?.textContent !== '0');
    await page.waitForTimeout(300);
    reading = {refused, landed: await page.getByTestId('count').textContent(),
      fetches: modules.filter(path => path === module).length, errors};
    await page.close();
  });
  return reading;
}

const typedKept = ({value, saved, errors}) => assert.deepEqual({value, saved, errors}, {value: 'Typed early', saved: ['Typed early'], errors: []});
const savedInOrder = reading => assert.deepEqual(reading, {saved: ['A'], value: 'B', errors: []});
const stayedCleared = reading => assert.deepEqual(reading, {value: '', errors: []});
const stayedReplaced = reading => assert.deepEqual(reading, {url: 'about', heading: 'About', back: '', errors: []});
const stayedBack = reading => assert.deepEqual(reading, {url: '', heading: 'Home', forward: 'about', errors: []});
const landedOnce = reading => assert.deepEqual(reading, {refused: '0', landed: '1', fetches: 2, errors: []});

for (const engine of Object.keys(engines)) {
  test(`${engine} split notes fetches a route's module when it first shows the route`, async () => {
    const {out, regions} = sites.notes;
    const {continuation: runtime, templates} = regions;
    const browser = await suiteBrowser(engine, engines[engine]);
    await withPublicationHost(out, async origin => {
      const {page, errors, modules} = await openPage(browser);
      const saves = [];
      await serveNotes(page, saves);
      const response = await page.goto(origin);
      assert.equal(response.headers()['content-security-policy'], regions.policies['index.html']);
      for (const refused of ["'unsafe-eval'", "'unsafe-inline'", 'blob:']) assert.ok(!regions.policies['index.html'].includes(refused));
      await page.getByTestId('row-1').waitFor();
      assert.deepEqual(sorted(modules), sorted([runtime, templates.notes]), 'a cold load fetches the runtime and the list route');
      await page.getByTestId('row-1').click();
      await page.waitForURL(`${origin}notes/1`);
      await titled(page, 'Groceries');
      assert.deepEqual(modules.slice(2), [templates.note], 'the first detail fetches the detail route once');
      const opened = modules.length;
      await page.goBack();
      await page.waitForURL(origin);
      await page.getByTestId('row-2').click();
      await page.waitForURL(`${origin}notes/2`);
      await titled(page, 'Ideas');
      await page.goBack();
      await page.waitForURL(origin);
      await page.getByTestId('row-1').click();
      await titled(page, 'Groceries');
      await page.goBack();
      await page.goForward();
      await page.waitForURL(`${origin}notes/1`);
      await page.goBack();
      await page.getByTestId('row-2').click();
      await titled(page, 'Ideas');
      await page.getByTestId('title').fill('Ideas, kept');
      const saved = page.waitForResponse(r => r.request().method() === 'PATCH' && r.url().endsWith('/notes/2'));
      await page.getByTestId('save').click();
      assert.ok((await saved).ok());
      await titled(page, 'Ideas, kept');
      assert.deepEqual(saves.map(s => s.title), ['Ideas, kept']);
      assert.equal(modules.length, opened, 'later visits fetch nothing: ' + modules.join(' '));
      await noViolations(page, 'before the reload');
      await page.reload();
      await titled(page, 'Ideas, kept');
      assert.deepEqual(sorted(modules.slice(opened)), sorted([runtime, templates.note, templates.notes]), 'the reload opens the detail and the list under it');
      await noViolations(page, 'after the reload');
      assert.deepEqual(errors, []);
      await page.close();
    });
  }, 120000);

  test(`${engine} held and live presses preserve click counts`, async () => {
    await clickCounts(await suiteBrowser(engine, engines[engine]));
  }, 120000);

  test(`${engine} text typed while the modules load is kept`, async () => {
    typedKept(await typedEarly(await suiteBrowser(engine, engines[engine])));
  }, 120000);

  test(`${engine} a press held while the modules load sends what its fields held then`, async () => {
    savedInOrder(await savedBetween(await suiteBrowser(engine, engines[engine])));
  }, 120000);

  test(`${engine} a press held while the modules load keeps what it wrote into its field`, async () => {
    stayedCleared(await clearedEarly(await suiteBrowser(engine, engines[engine])));
  }, 120000);

  test(`${engine} a press held after a clearing press leaves the cleared field empty`, async () => {
    stayedCleared(await clearedEarly(await suiteBrowser(engine, engines[engine]), undefined, true));
  }, 120000);

  test(`${engine} a replace supersedes a navigation waiting for its route's module`, async () => {
    stayedReplaced(await replacedWhileOpening(await suiteBrowser(engine, engines[engine])));
  }, 120000);

  test(`${engine} a stack view behind the written notfound draws both item branches from the item module`, async () => {
    const {out, regions} = sites.stack;
    const {continuation: runtime, templates} = regions;
    const browser = await suiteBrowser(engine, engines[engine]);
    await withPublicationHost(out, async origin => {
      const {page, errors, modules} = await openPage(browser);
      await serveItems(page);
      await page.goto(origin);
      await texted(page, 'heading', 'Home');
      assert.deepEqual(sorted(modules), sorted([runtime, templates.home]), 'a cold home fetches no other route');
      assert.equal(await page.getByTestId('item-first').count(), 0);
      await page.getByTestId('open-item').click();
      await page.waitForURL(`${origin}items/a`);
      await texted(page, 'item-first', 'First stack item view');
      await texted(page, 'item-second-id', 'Second stack view of a');
      await page.waitForFunction(() => [...document.querySelectorAll('[data-testid=heading]')].some(n => n.textContent === 'Item a'));
      assert.deepEqual(modules.filter(path => path === templates.item), [templates.item], 'the item module is fetched once');
      await noViolations(page, 'the stack journey');
      assert.deepEqual(errors, []);
      await page.close();
    });
  }, 120000);

  test(`${engine} a Back supersedes a navigation waiting for its route's module`, async () => {
    stayedBack(await backWhileOpening(await suiteBrowser(engine, engines[engine])));
  }, 120000);

  test(`${engine} a tampered module never runs`, async () => {
    const {out, regions} = sites.notes;
    const browser = await suiteBrowser(engine, engines[engine]);
    await withPublicationHost(out, async origin => {
      for (const module of [regions.templates.notes, regions.continuation]) {
        const bytes = readFileSync(join(out, module.slice(1)), 'utf8');
        const {page} = await openPage(browser);
        await serveNotes(page);
        await page.route(`**${module}`, route => route.fulfill({body: 'window.tampered=1;' + bytes, contentType: 'text/javascript'}));
        await page.goto(origin);
        await page.waitForFunction(() => document.readyState === 'complete');
        await page.waitForTimeout(500);
        assert.equal(await page.evaluate(() => window.tampered), undefined, module);
        assert.equal(await page.getByTestId('row-1').count(), 0, 'the list stays unrendered without activation');
        await page.close();
      }
    });
  }, 120000);

  test(`${engine} a press held for a failed fetch is refused and the next press lands once`, async () => {
    const browser = await suiteBrowser(engine, engines[engine]);
    for (const module of [sites.read.regions.templates.item, sites.read.regions.continuation])
      landedOnce(await heldPress(browser, module));
  }, 120000);

  test(`${engine} an app that only reads data splits and navigates`, async () => {
    const {out, regions} = sites.read;
    const {continuation: runtime, templates} = regions;
    const browser = await suiteBrowser(engine, engines[engine]);
    await withPublicationHost(out, async origin => {
      const {page, errors, modules} = await openPage(browser);
      await serveItems(page);
      await page.goto(origin);
      await page.getByTestId('destination').fill('/items/a');
      await page.getByTestId('push').click();
      await page.waitForURL(`${origin}items/a`);
      await texted(page, 'heading', 'Item a');
      await texted(page, 'item-first', 'First item view');
      await texted(page, 'item-second-id', 'Second view of a');
      assert.deepEqual(sorted(modules), sorted([runtime, templates.home, templates.item]), 'the item route is fetched when first shown');
      await page.getByTestId('increment').click();
      await texted(page, 'count', '1');
      await page.goBack();
      await page.waitForURL(origin);
      await page.getByTestId('destination').fill('/items/b');
      await page.getByTestId('push').click();
      await texted(page, 'heading', 'Item b');
      assert.equal(modules.length, 3, 'a second item fetches nothing: ' + modules.join(' '));
      await noViolations(page, 'the read-only journey');
      assert.deepEqual(errors, []);
      await page.close();
    });
  }, 120000);

  test(`${engine} a home branch on a query that names a route draws on a cold entry`, async () => {
    const {out, regions} = sites.read;
    const browser = await suiteBrowser(engine, engines[engine]);
    await withPublicationHost(out, async origin => {
      const {page, errors, modules} = await openPage(browser);
      await serveItems(page);
      await page.goto(`${origin}?q=about`);
      await texted(page, 'query-about-title', 'Asked about: the query names a route');
      await texted(page, 'query', 'about');
      assert.deepEqual(sorted(modules), sorted([regions.continuation, regions.templates.home]), 'a cold entry fetches no other route');
      await noViolations(page, 'the cold query entry');
      assert.deepEqual(errors, []);
      await page.close();
    });
  }, 120000);

  test(`${engine} a cold entry reads its query as the monolithic publication does`, async () => {
    const browser = await suiteBrowser(engine, engines[engine]);
    const read = async site => {
      const readings = [];
      await withPublicationHost(sites[site].out, async origin => {
        for (const entry of ['?q=hi', '?q=a=b', '?utm=%ZZ']) {
          const {page, errors} = await openPage(browser);
          await serveItems(page);
          await page.goto(origin + entry);
          await page.getByTestId('destination').fill('/about');
          await page.getByTestId('push').click();
          await page.waitForURL(`${origin}about`);
          await texted(page, 'url', '/about');
          await page.goBack();
          await page.waitForURL(url => url.pathname !== '/about');
          await page.waitForFunction(() => document.querySelector('[data-testid=url]').textContent !== '/about');
          const text = id => page.getByTestId(id).textContent();
          readings.push({entry, url: await text('url'), query: await text('query'), sort: await text('sort'), back: page.url().slice(origin.length), errors});
          await page.close();
        }
      });
      return readings;
    };
    const split = await read('routes');
    assert.deepEqual(split, await read('routesWhole'));
    assert.equal(split[0].query, 'hi', 'the query is rendered');
  }, 120000);
}

// The manifest as the law reads it: padded to `units` with units no route names, ahead of the
// routes', and counting each lookup, membership test and enumeration of a key.
function countManifest() {
  self.manifestWork = 0;
  self.regionManifest = (paths, units) => {
    const padded = {};
    for (let unit = Object.keys(paths).length; unit < units; unit++) padded['unit' + unit] = 'regions/unit' + unit + '.js';
    Object.assign(padded, paths);
    const counted = trap => (...args) => { self.manifestWork++; return Reflect[trap](...args); };
    return new Proxy(padded, {get: counted('get'), has: counted('has'), ownKeys: counted('ownKeys'),
      getOwnPropertyDescriptor: counted('getOwnPropertyDescriptor')});
  };
}

// The runtime with its manifest read through the counter, then `seed` applied.
function counting(units, seed = text => text) {
  return text => {
    const head = 'const regionPaths=', end = text.indexOf('}') + 1;
    assert.ok(text.startsWith(head) && text[end] === ';', 'the runtime opens with its manifest');
    return seed(`${head}self.regionManifest(${text.slice(head.length, end)},${units})${text.slice(end)}`);
  };
}

// Each need of a cold load and a walk, with the manifest work and the fetches it made: the cold
// load names the list route over its edge to the runtime and fetches both; the first detail
// names its route and fetches it; a second detail names a present route.
async function lawReadings(browser, units, seed) {
  const site = sites.notes;
  const readings = [];
  await withPublicationHost(site.out, async origin => {
    const {page, modules, errors} = await openPage(browser);
    await serveNotes(page);
    await seedRuntime(page, site, counting(units, seed));
    await page.addInitScript(countManifest);
    const sample = async (need, r, e, m) => {
      const [work, fetched] = [await page.evaluate(() => self.manifestWork), modules.splice(0)];
      await page.evaluate(() => { self.manifestWork = 0; });
      readings.push({need, r, e, m, work, fetched});
    };
    await page.goto(origin);
    await page.getByTestId('row-1').waitFor();
    await sample('cold load', 1, 1, 2);
    await page.getByTestId('row-1').click();
    await titled(page, 'Groceries');
    await sample('first detail', 1, 0, 1);
    await page.goBack();
    await page.getByTestId('row-2').click();
    await titled(page, 'Ideas');
    await sample('second detail', 1, 0, 0);
    assert.deepEqual(errors, [], `${units} units: the page raised nothing`);
    await page.close();
  });
  return readings;
}

function law(readings, units) {
  for (const {need, r, e, m, work, fetched} of readings) {
    assert.equal(new Set(fetched).size, fetched.length, `${units} units, ${need}: one fetch per absent group (${fetched.join(' ')})`);
    assert.equal(fetched.length, m, `${units} units, ${need}: fetches ${fetched.join(' ')}`);
    const bound = m ? 2 * r + e + 2 * m : 2 * r;
    assert.ok(work <= bound, `${units} units, ${need}: the loader's manifest work ${work} exceeds ${m ? '2r + e + 2m' : '2r'} = ${bound}`);
  }
}

async function lawAtThreeSizes(seed) {
  const browser = await suiteBrowser('chromium', engines.chromium);
  const readings = {};
  for (const units of [8, 64, 512]) {
    readings[units] = await lawReadings(browser, units, seed);
    law(readings[units], units);
  }
  const work = units => readings[units].map(reading => reading.work);
  assert.deepEqual(work(512), work(8), 'the loader does the same manifest work at 8 and 512 units');
  assert.deepEqual(work(64), work(8), 'the loader does the same manifest work at 8 and 64 units');
  console.info('DATA_SPLIT_LOADER_LAW', JSON.stringify(readings));
}

const anchor = 'import(regionPaths[name])';
const once = text => { assert.equal(text.split(anchor).length, 2, 'the seed has exactly one anchor'); return text; };
test('the data split loader keeps the law at 8, 64 and 512 units', () => lawAtThreeSizes(), 180000);
test('the law refuses a loader that fetches a route module twice', () =>
  assert.rejects(() => lawAtThreeSizes(text => once(text).replace(anchor,
    "import(regionPaths[name]).then(m=>import(regionPaths[name]+'?again').then(()=>m))")), /one fetch per absent group/), 180000);
test('the law refuses a loader that scans its manifest', () =>
  assert.rejects(() => lawAtThreeSizes(text => once(text).replace(anchor,
    'import((()=>{for(const key in regionPaths)if(key===name)return regionPaths[key]})())')),
  /exceeds|the same manifest work/), 180000);

// The typing and held-press checks refuse pages that lose what they claim is kept.
// A seeded page ran, raised nothing, and lost the typed text from the field and the save.
const lostTyped = reading => {
  assert.deepEqual(reading.errors, [], 'the seeded page raised nothing');
  assert.equal(reading.seeded, true, 'the seed ran');
  assert.notEqual(reading.value, 'Typed early', 'the field lost the typed text');
  assert.ok(!reading.saved.includes('Typed early'), 'the save lost the typed text: ' + reading.saved);
  assert.throws(() => typedKept(reading));
};
test('the typing check refuses a boot that refuses typed text', async () => {
  lostTyped(await typedEarly(await suiteBrowser('chromium', engines.chromium), page => seedDocument(page, html =>
    replaceOnce(html, 'd.held=[];', "d.held=[];self.regionSeeded=1;r.addEventListener('beforeinput',e=>e.preventDefault(),true);"))));
}, 120000);
test('the typing check refuses an activation that cannot adopt the typed field', async () => {
  lostTyped(await typedEarly(await suiteBrowser('chromium', engines.chromium), page => seedRuntime(page, sites.notes, text =>
    replaceOnce(text, 'r.exactLaunchScript?.remove();',
      "r.exactLaunchScript?.remove();self.regionSeeded=1;r.querySelector('[data-testid=title]').remove();"))));
}, 120000);
test('click counts expose a replay that synthesizes a plain click', async () => {
  await clickCounts(await suiteBrowser('chromium', engines.chromium), page => seedRuntime(page, sites.read, text =>
    replaceOnce(text, "n.dispatchEvent(new MouseEvent('click',e))", "n.click()")));
}, 120000);
test('the order check refuses a runtime that delivers held presses after every edit', async () => {
  const reading = await savedBetween(await suiteBrowser('chromium', engines.chromium), page => seedRuntime(page, sites.notes, text =>
    replaceOnce(text, '{put(values,last);', '{')));
  assert.throws(() => savedInOrder(reading));
}, 120000);
test('the clearing check refuses a runtime that writes back every field after the presses', async () => {
  const reading = await clearedEarly(await suiteBrowser('chromium', engines.chromium), page => seedRuntime(page, sites.read, text =>
    replaceOnce(text, 'if(last)put(now,last);', 'put(now);')));
  assert.deepEqual(reading.errors, []);
  assert.equal(reading.value, 'A', 'the seed wrote the typed text back');
  assert.throws(() => stayedCleared(reading));
}, 120000);
test('the clearing check refuses a runtime that gives a later press every field its press held', async () => {
  const reading = await clearedEarly(await suiteBrowser('chromium', engines.chromium), page => seedRuntime(page, sites.read, text =>
    replaceOnce(text, 'put(values,last);', 'put(values);')), true);
  assert.deepEqual(reading.errors, []);
  assert.equal(reading.value, 'A', 'the seed wrote the typed text back');
  assert.throws(() => stayedCleared(reading));
}, 120000);
test('the replace check refuses a runtime that counts no visit for a loaded navigation', async () => {
  const reading = await replacedWhileOpening(await suiteBrowser('chromium', engines.chromium), page => seedRuntime(page, sites.read, text =>
    replaceOnce(text, 'if(routeTop()!==o)regionVisit++;', '')));
  assert.deepEqual(reading.errors, []);
  assert.throws(() => stayedReplaced(reading));
}, 120000);
test('the Back check refuses a runtime that runs a superseded navigation', async () => {
  const reading = await backWhileOpening(await suiteBrowser('chromium', engines.chromium), page => seedRuntime(page, sites.read, text =>
    replaceOnce(text, 't===regionVisit&&u===location.href&&', '')));
  assert.throws(() => stayedBack(reading));
}, 120000);
test('the held-press check refuses a boot that keeps the presses of a failed fetch', async () => {
  const {regions} = sites.read;
  const reading = await heldPress(await suiteBrowser('chromium', engines.chromium), regions.templates.item, page => seedDocument(page, html =>
    replaceOnce(html, 'd.held?.splice(0);', '')));
  assert.throws(() => landedOnce(reading));
}, 120000);
