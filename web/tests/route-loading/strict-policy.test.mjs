// A split app runs under the document policy its build emits: no `unsafe-eval`,
// no `unsafe-inline`; each chunk is authenticated before execution.
import assert from 'node:assert/strict';
import {afterAll, beforeAll, test} from 'bun:test';
import {createHash} from 'node:crypto';
import {get as httpGet} from 'node:http';
import {mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {checkResponsePolicy, importMap, policyOf, refusesToListen, refusesUnopenedContinuation, refusesUnrecordedBoot,
  withPublicationHost, withStaticHandler} from './publication-host.mjs';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';
import {literalSource} from './admission-fixtures.mjs';
import {countDoors, pressModule, publicationCLI, seedPress} from './literal-browser.mjs';
import {contract, countBookkeeping, sized} from './loader-law.mjs';

const root = resolve(import.meta.dir, '../../..');
const fixture = import.meta.dir;
const engines = {
  chromium: {},
  firefox: process.env.FIREFOX_BIN ? {executablePath: process.env.FIREFOX_BIN} : {},
  webkit: process.env.WEBKIT_BIN ? {executablePath: process.env.WEBKIT_BIN} : {},
};
let work, site, publisher;

function publishSite(name, text, record = false, relativeOut = false, deferred = true, settings = {}) {
  const app = join(work, name);
  mkdirSync(app);
  writeFileSync(join(app, 'app.contract'), text);
  const manifest = JSON.parse(readFileSync(join(fixture, 'app.json')));
  writeFileSync(join(app, 'app.json'), JSON.stringify({...manifest, ...settings}));
  const out = join(work, name + '-site');
  const run = Bun.spawnSync([publisher, 'route_loading_publication', '--ignored', '--exact', '--nocapture'], {
    cwd: relativeOut ? work : root, env: {...process.env,
      EXACT_ROUTE_LOADING_BUILD: JSON.stringify([app, relativeOut ? name + '-site' : out, false, deferred]),
      ...(record && {EXACT_ROUTE_LOADING_ENVELOPE: '1'})},
  });
  assert.equal(run.exitCode, 0, run.stdout.toString() + run.stderr.toString());
  const lines = run.stdout.toString().split('\n');
  const result = JSON.parse(lines.find(l => l.startsWith('ROUTE_LOADING_JSON=')).slice('ROUTE_LOADING_JSON='.length));
  if (record) {
    const line = lines.find(l => l.startsWith('ROUTE_LOADING_ENVELOPE='));
    writeFileSync(out + '.json', line.slice('ROUTE_LOADING_ENVELOPE='.length));
  }
  return {out, regions: result.regions};
}

beforeAll(async () => {
  const build = Bun.spawn(['cargo', 'test', '-p', 'exact-static-web', '--test', 'cold-entries', '--no-run', '--message-format=json'], {
    cwd: root, env: {...process.env, CARGO_INCREMENTAL: '0'}, stdout: 'pipe', stderr: 'inherit',
  });
  const messages = (await new Response(build.stdout).text()).trim().split('\n').map(line => JSON.parse(line));
  assert.equal(await build.exited, 0);
  publisher = messages.find(m => m.target?.name === 'cold-entries' && m.executable)?.executable;
  work = realpathSync(mkdtempSync(join(root, 'target/strict-policy-')));
  site = publishSite('app', contract, true);
}, 300000);
afterAll(() => { if (work) rmSync(work, {force: true, recursive: true}); });

test('parameter shells share an authenticated URL module and retain edits through handoff', async () => {
  const anchor = '  about "/about" render=build';
  assert.equal(contract.split(anchor).length, 2);
  const routes = Array.from({length: 8}, (_, i) => `  extra${i} "/extra${i}/:value${i}" render=request`);
  const marker = 'text "Item" testId="item"';
  assert.equal(contract.split(marker).length, 2);
  const source = contract.replace(anchor, [anchor, ...routes].join('\n'))
    .replace(marker, 'text "Item /*region.data*/ /*integrity{*/" testId="item"');
  const {out, regions} = publishSite('shared-url', source, true);
  const shell = n => readFileSync(join(out, `routes/${n}.html`), 'utf8');
  const opening = shell(1);
  const map = importMap(opening);
  const module = map.imports['regions/url'];
  const artifact = join(out, module);
  const bytes = readFileSync(artifact);
  const digest = createHash('sha256').update(bytes).digest('base64url');
  assert.equal(module, `/regions/${digest}.js`);
  assert.equal(map.integrity[module], `sha256-${digest}`);
  assert.match(bytes.toString(), /extra7/);
  for (const n of [1, 3, 10]) {
    assert.ok(shell(n).includes(`verifiedRegion("${module.slice(1)}",`));
    assert.doesNotMatch(shell(n), /function routeURL\(/);
    const {imports, integrity} = importMap(shell(n));
    assert.equal(imports['regions/url'], module);
    assert.equal(integrity[module], `sha256-${digest}`);
    assert.ok(Object.keys(integrity).length <= 4);
    assert.ok(integrity[regions.continuation]);
    assert.ok(integrity[regions.templates[n === 1 ? 'item' : `extra${n - 3}`]]);
    assert.equal(integrity[regions.templates.about], undefined);
  }
  assert.equal(regions.policies['routes/1.html'], policyOf(opening, true));
  const record = out + '.json', original = readFileSync(record, 'utf8');
  const envelope = JSON.parse(original);
  envelope.result.regions.policies['routes/1.html'] = policyOf(opening);
  try {
    writeFileSync(record, JSON.stringify(envelope));
    await refusesToListen(out, /policy for routes\/1\.html.*blob:/);
  } finally {
    writeFileSync(record, original);
  }
  const file = 'routes/1.html', document = join(out, file);
  const checkRecord = async (changed, update, reason) => {
    assert.notEqual(changed, opening);
    const seeded = JSON.parse(original);
    const artifact = seeded.artifacts.find(artifact => artifact.path.endsWith('/' + file));
    artifact.revision = createHash('sha256').update(changed).digest('hex');
    update(seeded.result.regions, changed);
    try {
      writeFileSync(document, changed);
      writeFileSync(record, JSON.stringify(seeded));
      await refusesToListen(out, reason);
    } finally {
      writeFileSync(document, opening);
      writeFileSync(record, original);
    }
  };
  const mapTag = /<script type="importmap">([\s\S]*?)<\/script>/;
  assert.equal(opening.match(new RegExp(mapTag.source, 'g')).length, 1);
  await refusesUnrecordedBoot(out, file, false);
  await refusesUnrecordedBoot(out, 'index.html', true);
  const updateMap = async (change, reason) => {
    const changed = opening.replace(mapTag, (_, body) => {
      const map = JSON.parse(body);
      change(map);
      return '<script type="importmap">' + JSON.stringify(map) + '</script>';
    });
    await checkRecord(changed, (regions, html) => {
      regions.policies[file] = policyOf(html, true);
    }, reason);
  };
  assert.notEqual(regions.templates.item, regions.templates.about);
  await updateMap(({imports, integrity}) => {
    imports[regions.templates.item.slice(1)] = regions.templates.about;
    integrity[regions.templates.about] = 'sha256-' + regions.templates.about.slice(9, -3);
  }, /import map for routes\/1\.html.*unsupported entries/);
  await updateMap(({integrity}) => {
    integrity[regions.templates.about] = 'sha256-' + regions.templates.about.slice(9, -3);
  }, /import map for routes\/1\.html.*unexpected integrity/);
  // Another route's template, with a matching map and entry, is not this shell's dependency.
  assert.equal(regions.entries[file].route, 'item');
  assert.equal(regions.entries[file].template, regions.templates.item);
  const aboutShell = opening.replace(mapTag, (_, body) => {
    const map = JSON.parse(body);
    assert.ok(map.integrity[regions.templates.item]);
    delete map.integrity[regions.templates.item];
    map.integrity[regions.templates.about] = 'sha256-' + regions.templates.about.slice(9, -3);
    return '<script type="importmap">' + JSON.stringify(map) + '</script>';
  });
  for (const [route, reason] of [
    [null, /import map for routes\/1\.html names a template other than its route's/],
    ['about', /route table serves routes\/1\.html for a route other than about/],
  ]) {
    await checkRecord(aboutShell, (regions, html) => {
      regions.policies[file] = policyOf(html, true);
      regions.entries[file].template = regions.templates.about;
      if (route) regions.entries[file].route = route;
    }, reason);
  }
  // The content-addressed continuation, not the envelope, names each route's template: a record
  // that gives item about's template in its table, entry and map still disagrees with it.
  assert.ok(readFileSync(join(out, regions.continuation), 'utf8').startsWith('const regionPaths={'));
  await checkRecord(aboutShell, (regions, html) => {
    regions.policies[file] = policyOf(html, true);
    regions.templates.item = regions.entries[file].template = regions.templates.about;
  }, /continuation opens item with another template than the envelope records/);
  const browser = await suiteBrowser('chromium', engines.chromium);
  try {
    await withPublicationHost(out, async origin => {
      const page = await browser.newPage();
      await page.addInitScript(countDoors);
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      const requested = Promise.withResolvers();
      const delivery = Promise.withResolvers();
      await page.route(`**${module}`, async route => {
        requested.resolve();
        await delivery.promise;
        await route.continue();
      });
      const loaded = page.goto(new URL('/items/open', origin).href, {waitUntil: 'domcontentloaded'});
      try {
        await requested.promise;
        assert.equal(await page.getByTestId('item').textContent(), 'Item /*region.data*/ /*integrity{*/');
        assert.equal(await page.getByTestId('count').textContent(), '0');
      } finally {
        delivery.resolve();
      }
      await loaded;
      await page.waitForFunction(() => self.doors > 0);
      await page.getByTestId('increment').click();
      assert.equal(await page.getByTestId('count').textContent(), '1');
      await page.getByTestId('about-link').click();
      await page.getByTestId('about').waitFor();
      assert.equal(await page.getByTestId('count').textContent(), '1');
      await page.goto(new URL('/extra7/fresh', origin).href);
      await page.waitForFunction(() => self.doors > 0);
      await page.getByTestId('increment').click();
      assert.equal(await page.getByTestId('count').textContent(), '1');
      assert.deepEqual(errors, []);
      const refused = await browser.newPage();
      const withoutIntegrity = opening.replace(/(<script type="importmap">).*?(<\/script>)/s,
        (_, open, close) => open + JSON.stringify({imports: map.imports}) + close);
      assert.notEqual(withoutIntegrity, opening);
      const incoming = new URL('/items/open', origin).href;
      await refused.route(incoming, route => route.fulfill({
        contentType: 'text/html',
        headers: {'content-security-policy': policyOf(withoutIntegrity, true)},
        body: withoutIntegrity,
      }));
      await refused.route(`**${module}`, route => route.fulfill({
        contentType: 'text/javascript',
        body: `export const routeRows=[],paramNames=[],routePathname=()=>{},routeURL=()=>{},urlEncode=()=>{},regionLoader=()=>()=>{},open=()=>{};
          document.body.dataset.unverified = "ran";`,
      }));
      const failed = refused.waitForEvent('console', message => message.text().includes('Region integrity check failed'));
      await refused.goto(incoming);
      assert.equal(await refused.locator('body').getAttribute('data-unverified'), null);
      await failed;
      assert.equal(await refused.locator('body').getAttribute('data-unverified'), null);
      assert.equal(await refused.getByTestId('count').textContent(), '0');
      assert.equal(await refused.getByTestId('item').textContent(), 'Item /*region.data*/ /*integrity{*/');
      assert.equal(await refused.getByTestId('item').isVisible(), true);
      await refused.getByTestId('about-link').click();
      await refused.waitForURL(new URL('/about', origin).href);
      await refused.getByTestId('about').waitFor();

      const compatible = await browser.newPage();
      await compatible.addInitScript(countDoors);
      await compatible.route(incoming, route => route.fulfill({
        contentType: 'text/html',
        headers: {'content-security-policy': policyOf(withoutIntegrity, true)},
        body: withoutIntegrity,
      }));
      await compatible.goto(incoming);
      await compatible.waitForFunction(() => self.doors > 0);
      await compatible.getByTestId('increment').click();
      await compatible.waitForFunction(() => document.querySelector('[data-testid=count]').textContent === '1');

    });
  } finally {
    await browser.close();
  }
}, 60000);

test('a shell the split keeps whole opens other routes and runs their handlers', async () => {
  const anchor = '  about "/about" render=build', marker = '        text "Item" testId="item"\n';
  assert.equal(contract.split(anchor).length, 2);
  assert.equal(contract.split(marker).length, 2);
  const routes = Array.from({length: 8}, (_, i) => `  extra${i} "/extra${i}/:value${i}" render=request`);
  // Reading the stack needs the router, so the item shell keeps its full activation.
  const source = contract.replace(anchor, [anchor, ...routes].join('\n'))
    .replace(marker, marker + '        text `${stack(nav).length}` testId="depth"\n');
  const {out, regions} = publishSite('kept-shell', source, true);
  assert.ok(regions.shared_url);
  assert.equal(regions.policies['routes/1.html'], undefined);
  assert.ok(regions.policies['routes/3.html']);
  const browser = await suiteBrowser('chromium', engines.chromium);
  try {
    await withPublicationHost(out, async origin => {
      const page = await browser.newPage(), errors = [];
      page.on('pageerror', error => errors.push(error.message));
      const count = n => page.waitForFunction(n => document.querySelector('[data-testid=count]')?.textContent === n, String(n));
      await page.goto(new URL('/items/one', origin).href);
      await page.getByTestId('depth').waitFor();
      await page.getByTestId('increment').click();
      await count(1);
      await follow(page, 'about-link', 'about');
      await page.getByTestId('increment').click();
      await count(2);
      await follow(page, 'item-link', 'item');
      assert.deepEqual(errors, []);
    });
  } finally {
    await browser.close();
  }
}, 120000);

test('a local timer fires while the shared URL request is held', async () => {
  const source = contract
    .replace('  about "/about" render=build', Array.from({length: 8},
      (_, i) => `  more${i} "/more${i}/:id" render=request`).concat('  about "/about" render=build').join('\n'))
    .replace('  view\n', '  task timer when true\n    after(300, increment)\n  view\n')
    .replace('        text "Item" testId="item"', '        text top(nav).params.id testId="item"');
  const {out} = publishSite('timer-with-shared-url', source, true);
  const shell = readFileSync(join(out, 'routes/1.html'), 'utf8');
  const module = importMap(shell).imports['regions/url'];
  assert.ok(module, 'the timer entry belongs to a publication with a shared URL module');
  await refusesUnrecordedBoot(out, 'routes/1.html', true);
  const browser = await suiteBrowser('chromium', engines.chromium);
  try {
    await withPublicationHost(out, async origin => {
      const page = await browser.newPage();
      const held = Promise.withResolvers(), release = Promise.withResolvers();
      await page.route(`**${module}`, async request => {
        held.resolve();
        await release.promise;
        await request.continue();
      });
      const loaded = page.goto(new URL('/items/one', origin).href);
      try {
        await held.promise;
        await page.waitForFunction(() => document.querySelector('[data-testid=count]').textContent === '1',
          null, {timeout: 2000});
        assert.equal(await page.getByTestId('item').textContent(), 'one');
      } finally {
        release.resolve();
        await loaded;
      }
    });
  } finally {
    await browser.close();
  }
}, 60000);

test('a timer shell whose links resolve at run time keeps every route row', async () => {
  const link = '        link href=path("about") testId="about-link"\n          text "About"';
  assert.equal(contract.split(link).length, 2);
  const source = contract
    .replace('  about "/about" render=build', Array.from({length: 8},
      (_, i) => `  more${i} "/more${i}/:id" render=request`).concat('  about "/about" render=build').join('\n'))
    .replace('  view\n', '  derive target = "/about"\n  task timer when true\n    after(300, increment)\n  view\n')
    .replace(link, ['        link href=target testId="about-link"', '          text "About"',
      '        for listed in ["/about"] key=listed', '          link href=listed testId="listed-link"',
      '            text "Listed"'].join('\n'));
  const {out} = publishSite('timer-runtime-hrefs', source, true);
  const shell = readFileSync(join(out, 'routes/1.html'), 'utf8');
  assert.ok(importMap(shell).imports['regions/url'], 'the timer shell belongs to a shared publication');
  assert.match(shell, /<script data-exact-region-boot>/);
  // A runtime href is resolved against the whole table, not the one local route row.
  assert.doesNotMatch(shell, /coldParams/);
  const browser = await suiteBrowser('chromium', engines.chromium);
  try {
    await withPublicationHost(out, async origin => {
      const page = await browser.newPage();
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      await page.goto(new URL('/items/one', origin).href);
      await page.waitForFunction(() => document.querySelector('[data-testid=count]').textContent === '1');
      assert.equal(await page.getByTestId('about-link').getAttribute('href'), '/about');
      assert.equal(await page.getByTestId('listed-link').getAttribute('href'), '/about');
      assert.doesNotMatch(await page.locator('body').textContent(), /UnknownRoute/);
      await page.getByTestId('listed-link').click();
      await page.getByTestId('about').waitFor();
      assert.deepEqual(errors, []);
    });
  } finally {
    await browser.close();
  }
}, 60000);

for (const engine of Object.keys(engines)) {
  test(engine + ' refuses an unverified template preload and retries the same route', async () => {
    const routes = Array.from({length: 8}, (_, i) => `  defer${i} "/defer${i}/:id" render=request`);
    const source = contract.replace('component App', routes.join('\n') + '\n\ncomponent App');
    const {out, regions} = publishSite('preloaded-' + engine, source, true);
    const template = regions.templates.about;
    const valid = readFileSync(join(out, template), 'utf8');
    const browser = await suiteBrowser(engine, engines[engine]);
    try {
      await withPublicationHost(out, async origin => {
        const page = await browser.newPage();
        await page.addInitScript(countDoors);
        await page.addInitScript(() => {
          self.failures = [];
          self.violations = [];
          navigation.addEventListener('navigateerror', event => self.failures.push(event.message));
          addEventListener('securitypolicyviolation', event => self.violations.push(event.violatedDirective));
        });
        let requests = 0, restored = false;
        await page.route('**' + template, route => {
          requests++;
          return route.fulfill({
            headers: {'content-type': 'text/javascript', 'cache-control': 'no-store'},
            body: restored ? valid : valid + '\n// Changed template bytes',
          });
        });
        const opening = new URL('/items/open', origin).href;
        await page.goto(opening);
        await page.waitForFunction(() => self.doors > 0);
        const preload = await page.evaluate(path => new Promise(resolve => {
          const link = document.createElement('link');
          link.rel = 'modulepreload';
          link.href = path;
          link.onload = () => resolve('loaded');
          link.onerror = () => resolve('refused');
          document.head.append(link);
        }), template);
        assert.equal(preload, 'loaded');
        assert.equal(requests, 1, 'the document preloaded the changed module before navigation');
        await page.getByTestId('increment').click();
        const follow = () => page.getByTestId('about-link').evaluate(link => link.click());
        await follow();
        await page.waitForFunction(url => self.failures.length === 1 && location.href === url, opening);
        assert.match((await page.evaluate(() => self.failures))[0], /Region integrity check failed/);
        assert.equal(requests, 2, 'authentication made a separate request');
        assert.equal(await page.getByTestId('about').count(), 0);
        assert.equal(await page.getByTestId('count').textContent(), '1');

        restored = true;
        await follow();
        await page.waitForFunction(() => self.failures.length > 1 || document.querySelector('[data-testid="about"]'));
        assert.equal(requests, 3, 'a rejected template is requested again');
        assert.equal(await page.getByTestId('about').count(), 1);
        assert.equal(new URL(page.url()).pathname, '/about');
        assert.equal(await page.getByTestId('count').textContent(), '1', 'the original document activated the route');
        assert.deepEqual(await page.evaluate(() => self.violations), []);
      });
    } finally {
      await browser.close();
    }
  }, 60000);
}

test('a shared parameter link waits for its own URL while the module is held', async () => {
  const declaration = '  about "/about" render=build';
  const link = 'link href=path("about") testId="about-link"';
  assert.equal(contract.split(declaration).length, 2);
  assert.equal(contract.split(link).length, 2);
  const routes = Array.from({length: 8}, (_, i) => `  more${i} "/more${i}/:id" render=request`);
  const source = contract.replace(declaration, [declaration, '  detail "/detail/:id" render=request', ...routes].join('\n'))
    .replace(link, 'link href=path("detail", top(nav).params.id) testId="about-link"')
    .replace('      if top(nav).name == "about"', `        for item, i in ["books"] key=item
          link href=path("detail", item) testId="constant-item"
            text "Books"
          link href=path("detail", i.toString()) testId="constant-index"
            text "First"
        for item, i in [top(nav).params.id] key=item
          link href=path("detail", item) testId="url-item"
            text "Current item"
          link href=path("detail", i.toString()) testId="url-index"
            text "Current position"
      if top(nav).name == "about"`)
    .replace('      button press=increment', '      if top(nav).name == "detail"\n        text top(nav).params.id testId="detail"\n      button press=increment');
  const routed = source.replace('  view\n    column', '  action follow(url: string)\n    nav = go(nav, url)\n  view\n    column navigationKey=top(nav).id.toString() navigate=follow');
  assert.notEqual(source, routed);
  const {out} = publishSite('pending-link', routed, true, false, null);
  const opening = readFileSync(join(out, 'routes/1.html'), 'utf8');
  const module = importMap(opening).imports['regions/url'];
  const browser = await suiteBrowser('chromium', engines.chromium);
  try {
    await withPublicationHost(out, async origin => {
      const page = await browser.newPage();
      const requested = Promise.withResolvers(), delivery = Promise.withResolvers();
      await page.route(`**${module}`, async request => {
        requested.resolve();
        await delivery.promise;
        await request.continue();
      });
      const incoming = new URL('/items/blue', origin).href;
      const loaded = page.goto(incoming);
      try {
        await requested.promise;
        const anchor = page.getByTestId('about-link');
        assert.equal(await anchor.getAttribute('href'), null);
        assert.equal(await page.getByTestId('constant-item').getAttribute('href'), '/detail/books');
        assert.equal(await page.getByTestId('constant-index').getAttribute('href'), '/detail/0');
        assert.equal(await page.getByTestId('url-item').getAttribute('href'), null);
        assert.equal(await page.getByTestId('url-index').getAttribute('href'), null);
        await anchor.click({force: true, noWaitAfter: true});
        assert.equal(page.url(), incoming);
      } finally {
        delivery.resolve();
      }
      await loaded;
      await page.waitForFunction(() => document.querySelector('[data-testid=about-link]').getAttribute('href') === '/detail/blue');
      const anchor = page.getByTestId('about-link');
      assert.equal(await anchor.getAttribute('href'), '/detail/blue');
      assert.equal(await page.getByTestId('constant-item').getAttribute('href'), '/detail/books');
      assert.equal(await page.getByTestId('constant-index').getAttribute('href'), '/detail/0');
      assert.equal(await page.getByTestId('url-item').getAttribute('href'), '/detail/blue');
      assert.equal(await page.getByTestId('url-index').getAttribute('href'), '/detail/0');
      await anchor.click();
      await page.getByTestId('detail').waitFor();
      assert.equal(await page.getByTestId('detail').textContent(), 'blue');
      assert.equal(new URL(page.url()).pathname, '/detail/blue');
    });
  } finally {
    await browser.close();
  }
}, 60000);

test('press-only shared URL modules omit the no-press door and manifest', async () => {
  const declaration = '  about "/about" render=build';
  const view = '      button press=increment testId="increment"';
  assert.equal(contract.split(declaration).length, 2);
  assert.equal(contract.split(view).length, 2);
  const routes = Array.from({length: 8}, (_, i) => `  press${i} "/press${i}/:id" render=request`);
  const source = contract.replace(declaration, [declaration, ...routes].join('\n'))
    .replace(view, '      link href=path("home")\n        text "Home"\n' + view);
  const {out, regions} = publishSite('press-only', source, true);
  const opening = readFileSync(join(out, 'routes/1.html'), 'utf8');
  const module = importMap(opening).imports['regions/url'];
  assert.ok(opening.includes(`verifiedRegion("${module.slice(1)}",`));
  assert.doesNotMatch(opening, /regionModules\.open/);
  const code = readFileSync(join(out, module), 'utf8');
  assert.match(code, /export function regionLoader/);
  assert.doesNotMatch(code, /export function open|const regionPaths=|const regionTarget=/);
  assert.equal(Object.keys(regions.policies).length, 11);
  assert.equal(await refusesUnopenedContinuation(out), 3, 'the press loader, its boot and the shared URL module');
}, 60000);

test('the static publication host sends the recorded policy on every cold route', () => withPublicationHost(site.out, async origin => {
  let browser;
  try {
    const rows = JSON.parse(readFileSync(join(site.out, 'routes.json')));
    const policies = site.regions.policies;
    const routes = rows.filter(row => row.pattern && !row.redirect);
    assert.deepEqual(routes.map(row => row.document).sort(), Object.keys(policies).sort());
    assert.equal(new Set(Object.values(policies)).size, routes.length, 'each route has its own policy');
    browser = await suiteBrowser('chromium', engines.chromium);
    const page = await browser.newPage();
    await page.addInitScript(countDoors);
    for (const {pattern, document} of routes) {
      const url = new URL(pattern.replace(':id', 'one'), origin);
      await checkResponsePolicy(url, policies[document]);
      await checkResponsePolicy(url, policies[document], 'HEAD');
      const response = await page.goto(url.href);
      assert.equal(await response.headerValue('content-security-policy'), policies[document]);
      await page.waitForFunction(() => self.doors > 0);
      await page.getByTestId('increment').click();
      assert.equal(await page.getByTestId('count').textContent(), '1', pattern);
    }
    const moved = rows.find(row => row.redirect);
    assert.ok(moved);
    const redirect = await fetch(new URL(moved.pattern, origin), {redirect: 'manual'});
    assert.equal(redirect.status, moved.status);
    assert.equal(redirect.headers.get('location'), moved.redirect);
    const missing = await fetch(new URL('/missing', origin));
    assert.equal(missing.status, 404);
    assert.equal(missing.headers.get('content-security-policy'), policies['404.html'] ?? null);
    await missing.body.cancel();
    const raw = readFileSync(join(site.out, 'index.html'), 'utf8');
    for (const encoding of ['gzip', 'br']) {
      const headers = {'accept-encoding': encoding};
      let compressed;
      for (let attempt = 0; attempt < 50; attempt++) {
        const response = await fetch(origin, {headers});
        if (response.headers.get('content-encoding') === encoding) {
          compressed = response;
          break;
        }
        await response.body.cancel();
        await Bun.sleep(20);
      }
      assert.ok(compressed, encoding);
      assert.equal(compressed.headers.get('content-security-policy'), policies['index.html']);
      assert.match(compressed.headers.get('vary'), /Accept-Encoding/);
      assert.equal(await compressed.text(), raw);
      const validator = compressed.headers.get('etag');
      assert.ok(validator);
      const validated = await fetch(origin, {headers: {...headers, 'if-none-match': validator}});
      assert.equal(validated.status, 304);
      assert.equal(validated.headers.get('content-security-policy'), policies['index.html']);
    }
    const chunkUrl = new URL(site.regions.templates.item, origin);
    const identity = {'accept-encoding': 'identity'};
    const chunk = await fetch(chunkUrl, {method: 'HEAD', headers: identity});
    assert.equal(chunk.status, 200);
    assert.equal(chunk.headers.get('content-security-policy'), null);

    assert.equal(chunk.headers.get('cache-control'), 'public, max-age=31536000, immutable');
    const etag = chunk.headers.get('etag');
    assert.ok(etag);
    const revalidated = await fetch(chunkUrl, {
      headers: {...identity, 'if-none-match': etag},
    });
    assert.equal(revalidated.status, 304);
    assert.equal(revalidated.headers.get('etag'), etag);
    assert.equal(revalidated.headers.get('cache-control'), chunk.headers.get('cache-control'));

    for (const path of ['/about/', '/about/index.html']) {
      const unmatched = await fetch(new URL(path, origin));
      assert.equal(unmatched.status, 404, path);
      assert.match(await unmatched.text(), /Not found/);
    }
    const shell = routes.find(row => row.pattern === '/items/:id');
    const bytes = readFileSync(join(site.out, shell.document), 'utf8');
    for (const id of ['%zz', '%FF']) {
      const response = await fetch(new URL('/items/' + id, origin));
      assert.equal(response.status, 200);
      assert.equal(response.headers.get('content-security-policy'), policies[shell.document]);
      assert.equal(await response.text(), bytes);
    }
    const coldPage = await browser.newPage({javaScriptEnabled: false});
    const encoded = new URL('/it%65ms/one', origin).href;
    await coldPage.goto(encoded);
    const reloaded = await coldPage.reload();
    assert.equal(new URL(reloaded.url()).pathname, '/it%65ms/one');
    assert.equal(reloaded.status(), 200);
    await coldPage.getByTestId('item').waitFor();
  } finally {
    await browser?.close();
  }
}, {compress: true}), 60000);

test('the direct static handler sends the recorded document policy', async () => {
  const check = async origin => {
    await checkResponsePolicy(origin, site.regions.policies['index.html']);
    await checkResponsePolicy(origin, site.regions.policies['index.html'], 'HEAD');
  };
  await withStaticHandler(site.out, check);
}, 60000);

test('the real host refuses invalid publication records', async () => {
  const path = site.out + '.json', original = readFileSync(path, 'utf8');
  try {
    for (const defect of ['truncated', 'omitted', 'weakened', 'no framing limit', 'missing boot hash', 'added blob', 'empty inventory',
      'missing route table', 'missing document', 'missing continuation', 'missing template', 'missing import-map target']) {
      const envelope = JSON.parse(original);
      const policies = envelope.result.regions.policies;
      assert.ok(policies['index.html']);
      if (defect === 'omitted') delete policies['index.html'];
      if (defect === 'weakened') policies['index.html'] = "script-src 'self' 'unsafe-inline'";
      if (defect === 'no framing limit') policies['index.html'] = policies['index.html'].split('; frame-ancestors')[0];
      if (defect === 'missing boot hash') {
        const html = readFileSync(join(site.out, 'index.html'), 'utf8');
        const [boot, ...other] = html.matchAll(/<script>([\s\S]*?)<\/script>/g);
        assert.ok(boot && !other.length, 'the cold document has one inline boot');
        const hashOf = body => ` 'sha256-${createHash('sha256').update(body).digest('base64')}'`;
        const hash = hashOf(boot[1]);
        assert.equal(policies['index.html'].split(hash).length, 2);
        policies['index.html'] = policies['index.html'].replace(hash, '');
        const map = html.match(/<script type="importmap">([\s\S]*?)<\/script>/)[1];
        assert.ok(policies['index.html'].includes(hashOf(map)));
      }
      if (defect === 'added blob') {
        assert.ok(!policies['index.html'].includes('blob:'));
        policies['index.html'] = policies['index.html'].replace(';', ' blob:;');
      }
      const {continuation, templates} = envelope.result.regions;
      const omitted = {
        'missing route table': '/routes.json',
        'missing document': '/about/index.html',
        'missing continuation': continuation,
        'missing template': templates.item,
      };
      if (defect === 'missing import-map target') {
        const html = readFileSync(join(site.out, 'index.html'), 'utf8');
        const map = importMap(html);
        omitted[defect] = Object.keys(map.integrity)
          .find(target => target !== continuation && !Object.values(templates).includes(target));
        assert.ok(omitted[defect], 'the map has a separate press module');
      }
      if (Object.hasOwn(omitted, defect)) {
        const target = omitted[defect];
        readFileSync(join(site.out, target));
        if (defect === 'missing document') delete policies[target.slice(1)];
        const {artifacts, result} = envelope;
        envelope.artifacts = artifacts.filter(artifact => !artifact.path.endsWith(target));
        result.files = result.files.filter(file => '/' + file.file !== target);
        assert.equal(envelope.artifacts.length, artifacts.length - 1);
      }
      if (defect === 'empty inventory') {
        envelope.artifacts = envelope.result.files = [];
        envelope.result.regions.policies = {};
      }
      const reason = {
        truncated: /Malformed build envelope/,
        'missing route table': /routes\.json/,
        'missing document': /route document.*inventory.*about\/index\.html/,
        'missing continuation': /continuation.*inventory/,
        'missing template': /template.*inventory/,
        'missing import-map target': /import map.*inventory/,
        'added blob': /policy for index\.html.*blob:/,
        'empty inventory': /empty inventory/,
      }[defect] ?? /policy for index\.html/;
      writeFileSync(path, defect === 'truncated' ? original.slice(0, -2) : JSON.stringify(envelope));
      await refusesToListen(site.out, reason);
      await withStaticHandler(site.out, async origin => {
        const response = await fetch(origin);
        assert.equal(response.status, 500);
        assert.equal(await response.text(), '');
      });
    }
  } finally {
    writeFileSync(path, original);
  }
}, 60000);

test('the host verifies the continuation on disk and in each shell', async () => {
  const record = site.out + '.json', original = readFileSync(record, 'utf8');
  const envelope = JSON.parse(original);
  const {continuation, policies} = envelope.result.regions;
  const module = join(site.out, continuation);
  const bytes = readFileSync(module);
  const file = 'routes/1.html', shell = join(site.out, file);
  const html = readFileSync(shell, 'utf8');
  const map = importMap(html);
  assert.ok(map.integrity[continuation]);
  delete map.integrity[continuation];
  const malformed = html.replace(/(<script type="importmap">).*?(<\/script>)/s,
    (_, open, close) => open + JSON.stringify(map) + close);
  assert.notEqual(malformed, html);
  policies[file] = policyOf(malformed);
  const artifact = envelope.artifacts.find(artifact => artifact.path.endsWith('/' + file));
  artifact.revision = createHash('sha256').update(malformed).digest('hex');
  try {
    writeFileSync(shell, malformed);
    writeFileSync(record, JSON.stringify(envelope));
    await refusesToListen(site.out, /routes\/1\.html.*omits integrity.*regions\//);
  } finally {
    writeFileSync(shell, html);
    writeFileSync(record, original);
  }
  try {
    writeFileSync(module, bytes.subarray(0, 1));
    await refusesToListen(site.out, /Publication file has changed: regions\//);
    rmSync(module);
    await refusesToListen(site.out, /regions\//);
  } finally {
    writeFileSync(module, bytes);
  }
  await withPublicationHost(site.out, origin => checkResponsePolicy(origin, policies['index.html']));
}, 60000);

// A second continuation that opens the press loader's templates, recorded in a resealed envelope
// and every import map, is not the one the press loader opens; a second loader that opens it is
// not the one each boot opens.
test('the host refuses a recorded continuation the press loader does not open', async () => {
  assert.equal(await refusesUnopenedContinuation(site.out), 2, 'one shared module, the press loader, and its boot');
  const record = site.out + '.json', original = readFileSync(record, 'utf8');
  const envelope = JSON.parse(original), {result: {regions}} = envelope;
  const saved = [];
  try {
    regions.press = null;
    const prefix = envelope.receipt.input.out.replace(/\/+$/, '') + '/';
    for (const [file, entry] of Object.entries(regions.entries)) {
      if (!entry.press) continue;
      const path = join(site.out, file), html = readFileSync(path, 'utf8');
      saved.push([path, html]);
      const forged = html.replace(/const regionPress="regions\/[^"]+";/, 'const regionPress=0;');
      assert.notEqual(forged, html, file);
      writeFileSync(path, forged);
      regions.policies[file] = policyOf(forged, !!regions.shared_url);
      envelope.artifacts.find(a => a.path === prefix + file).revision = createHash('sha256').update(forged).digest('hex');
    }
    assert.ok(saved.length > 0, 'at least one press shell');
    writeFileSync(record, JSON.stringify(envelope));
    await refusesToListen(site.out, /The region boot of .* opens another press loader than the envelope records/);
  } finally {
    for (const [path, html] of saved) writeFileSync(path, html);
    writeFileSync(record, original);
  }
}, 60000);

test('relative envelope paths resolve from another working directory', async () => {
  const {out, regions} = publishSite('relative', contract, true, true);
  const envelope = JSON.parse(readFileSync(out + '.json', 'utf8'));
  assert.equal(envelope.receipt.input.out, 'relative-site');
  assert.ok(envelope.artifacts.every(artifact => artifact.path.startsWith('relative-site/')));
  await withPublicationHost(out, origin => checkResponsePolicy(origin, regions.policies['index.html']));
}, 60000);

test('ordinary directories ignore sibling publication records', async () => {
  const out = join(work, 'origin');
  mkdirSync(out);
  writeFileSync(join(out, 'app.wasm'), 'existing origin asset');
  writeFileSync(out + '.json', JSON.stringify({
    verb: 'build', exit_code: 0, artifacts: [], result: {files: []},
    receipt: {tool: 'exact-static-web', input: {out}},
  }));
  const check = async origin => {
    const response = await fetch(new URL('app.wasm', origin), {headers: {'accept-encoding': 'identity'}});
    assert.equal(response.status, 200);
    assert.equal(await response.text(), 'existing origin asset');
  };
  await withPublicationHost(out, check, {mode: []});
  writeFileSync(out + '.json', '{');
  await withPublicationHost(out, check, {mode: []});
}, 60000);

test('directory mode serves a JavaScript build', async () => {
  const out = join(work, 'js-origin');
  mkdirSync(out);
  writeFileSync(join(out, '.exact-build.json'), '{"target":"js"}');
  writeFileSync(join(out, 'index.html'), '<h1>JavaScript target</h1>');
  await withPublicationHost(out, async origin => {
    const response = await fetch(origin, {headers: {accept: 'text/html'}});
    assert.equal(response.status, 200);
    assert.equal(await response.text(), '<h1>JavaScript target</h1>');
  }, {mode: []});
}, 60000);

test('invalid or retired modes never fall back to serving a directory', async () => {
  const out = join(work, 'copied-build');
  mkdirSync(out);
  writeFileSync(join(out, '.exact-build.json'), '{"target":"js","release":true}');
  const document = join(out, 'index.html');
  writeFileSync(document, '<h1>Release</h1>');
  await refusesToListen('--origin', /pass --publication/, {mode: []});
  for (const mode of [['--origin'], ['--pubication'], ['--publication', out], ['--publication', out, '--publication']]) {
    await refusesToListen(out, /pass --publication/, {mode});
  }
  assert.equal(readFileSync(document, 'utf8'), '<h1>Release</h1>');
}, 60000);

test('the static publication host preserves the status of an encoded literal route', async () => {
  const served = publishSite('encoded-path', `routes nav
  home "/" render=build
  cafe "/café" render=build
  accent "/é" render=build
  report "/reports|daily" render=build
  item "/items/:id" render=request
component App
  view
    column
      if top(nav).name == "cafe"
        head title="Cafe" status=410
        text "Cafe"
      else
        text "Hello"
`, true);
  await withPublicationHost(served.out, async origin => {
    const response = await fetch(new URL('/café', origin));
    assert.equal(response.status, 410);
    assert.match(await response.text(), />Cafe</);
    const {hostname, port} = new URL(origin);
    const raw = path => new Promise((resolve, reject) => {
      httpGet({hostname, port, path}, response => {
        response.resume();
        resolve(response);
      }).on('error', reject);
    });
    const redirect = await raw('/%63%61%66%C3%A9?from=alias');
    assert.equal(redirect.statusCode, 308);
    assert.equal(redirect.headers.location, '/caf%C3%A9?from=alias');
    assert.equal((await raw('/caf%C3%A9?from=alias')).statusCode, 410);
    const alias = await fetch(new URL('/é', origin), {redirect: 'manual'});
    assert.equal(alias.status, 200);
    assert.match(await alias.text(), />Hello</);
    for (const path of ['/reports|daily', '/reports%7Cdaily']) {
      const report = await fetch(new URL(path, origin));
      assert.equal(report.status, 200, path);
      assert.match(await report.text(), />Hello</);
    }
    const slash = await fetch(new URL('/it%2Fms/one', origin));
    assert.equal(slash.status, 404);
    assert.match(await slash.text(), /Not found/);
    const document = await fetch(new URL('/caf%C3%A9/index.html', origin));
    assert.equal(document.status, 404);
    assert.match(await document.text(), /Not found/);
  });
}, 60000);

test('a deferred entry binds the captured ancestor at the requested address', async () => {
  const item = '  item "/items/:id" render=request';
  const nested = contract.replace(item, '    group "/groups/:id" render=request\n    ' + item);
  const address = '/items/caf%C3%A9?campaign=test#top';
  const browser = await suiteBrowser('chromium');
  let opening;
  try {
    for (const deferred of [false, true]) {
      const {out, regions} = publishSite('ancestor-' + deferred, nested, true, false, deferred);
      assert.equal(!!regions, deferred);
      await withPublicationHost(out, async origin => {
        const page = await browser.newPage();
        await page.addInitScript(countDoors);
        await page.goto(new URL(address, origin).href);
        await page.getByTestId('item').waitFor();
        if (!deferred) {
          opening = await page.evaluate(() => navigation.currentEntry.getState().router);
          assert.deepEqual(opening.stack.map(v => v[2]), ['/', '/groups/caf%C3%A9', '/items/caf%C3%A9']);
          return;
        }
        await page.waitForFunction(() => self.doors > 0);
        await page.getByTestId('about-link').click();
        await page.getByTestId('about').waitFor();
        const departing = await page.evaluate(() => navigation.entries().at(-2).getState().router);
        assert.deepEqual(departing, opening);
        await page.goBack();
        await page.getByTestId('item').waitFor();
        const restored = await page.evaluate(() => navigation.currentEntry.getState().router.stack);
        assert.deepEqual(restored, opening.stack);
      });
    }
  } finally { await browser.close(); }
}, 60000);

test('encoded paths preserve explicit cold entries and their query', async () => {
  const served = publishSite('explicit-paths', `routes nav
  home "/" render=build
  item "/items/:id" render=request
component App
  view
    column
      head title=top(nav).url
      text top(nav).url
      text searchParam(top(nav), "q")
`, true, false, true, {web_entries: ['/items/one', '/items/two?q=ready', '/items/%25zz']});
  const rows = JSON.parse(readFileSync(join(served.out, 'routes.json')));
  const published = key => readFileSync(join(served.out, rows.find(row => row.url === key || row.pattern === key).document), 'utf8');
  const one = published('/items/one'), query = published('/items/two?q=ready'), sample = published('/items/:id');
  const percent = published('/items/%25zz');
  assert.match(one, /<title>\/items\/one<\/title>/);
  assert.match(query, /<title>\/items\/two\?q=ready<\/title>/);
  assert.notEqual(query, sample);
  assert.notEqual(percent, sample);
  await withPublicationHost(served.out, async origin => {
    const {hostname, port} = new URL(origin);
    const page = path => new Promise((resolve, reject) => {
      httpGet({hostname, port, path}, async response => {
        try {
          assert.equal(response.statusCode, 200, path);
          response.setEncoding('utf8');
          let body = '';
          for await (const chunk of response) body += chunk;
          resolve(body);
        } catch (error) {
          reject(error);
        }
      }).on('error', reject);
    });
    assert.equal(await page('/it%65ms/one'), one);
    assert.equal(await page('/it%65ms/two?q=ready'), query);
    // The codec decodes each name and value strictly before the materialized lookup.
    assert.equal(await page('/items/two?q=%72eady'), query);
    assert.equal(await page('/it%65ms/two?%71=%72%65ady'), query);
    for (const other of ['?q=%zzready', '?q=ready&q=ready', '?q']) assert.equal(await page('/items/two' + other), sample, other);
    assert.equal(await page('/it%65ms/two?q=other'), sample);
    assert.equal(await page('/it%65ms/one?q=other'), sample);
    assert.equal(await page('/items/%25zz'), percent);
    assert.equal(await page('/items/%zz'), sample);
  });
}, 60000);

test('a query shell preserves the authored status of its exact document', async () => {
  const served = publishSite('exact-status', `routes nav
  home "/" render=build
  item "/items/:id" render=request
component App
  state count = 0
  action follow(url: string)
    nav = go(nav, url)
  action increment
    count = count + 1
  view
    column navigationKey=top(nav).id.toString() navigate=follow
      if top(nav).name == "home"
        head title="Gone" status=410
        text "Gone"
        text searchParam(top(nav), "q")
      else
        text searchParam(top(nav), "q")
        button press=increment
          text count.toString()
`, true);
  const rows = JSON.parse(readFileSync(join(served.out, 'routes.json')));
  const exact = rows.find(row => row.url === '/');
  assert.equal(exact?.document, 'index.html');
  assert.ok(rows.some(row => row.pattern === '/' && row.document !== exact.document));
  await withPublicationHost(served.out, async origin => {
    const response = await fetch(origin);
    assert.equal(response.status, 410);
    assert.equal(await response.text(), readFileSync(join(served.out, exact.document), 'utf8'));
  });
}, 60000);

test('a publication without a route table keeps the authored status of its document', async () => {
  const served = publishSite('unrouted-status', `component App
  view
    column
      head title="Gone" status=410
      text "Gone"
`, true);
  assert.throws(() => readFileSync(join(served.out, 'routes.json')));
  const record = served.out + '.json', original = readFileSync(record, 'utf8');
  const envelope = JSON.parse(original);
  assert.deepEqual(envelope.result.statuses, {'index.html': 410});
  const bytes = readFileSync(join(served.out, 'index.html'), 'utf8');
  assert.doesNotMatch(bytes, /<script/);
  await withPublicationHost(served.out, async origin => {
    for (const path of ['/', '/index.html']) {
      const response = await fetch(new URL(path, origin));
      assert.equal(response.status, 410, path);
      assert.equal(await response.text(), bytes);
    }
  });
  try {
    envelope.result.statuses = {'missing.html': 410};
    writeFileSync(record, JSON.stringify(envelope));
    await refusesToListen(served.out, /Invalid recorded status for missing\.html/);
  } finally {
    writeFileSync(record, original);
  }
}, 60000);

test('a materialized URL that selects the notfound route starts the host', async () => {
  const missing = contract.replace('component App', '  notfound render=build\ncomponent App')
    .replace('      text "End"', '      if top(nav).name == "notfound"\n        text "Missing" testId="missing"\n      text "End"');
  const served = publishSite('gone-entry', missing, true, false, true, {web_entries: ['/gone']});
  const row = JSON.parse(readFileSync(join(served.out, 'routes.json'))).find(row => row.url === '/gone');
  assert.equal(served.regions.entries[row.document].route, 'notfound');
  assert.equal(served.regions.patterns.notfound, '');
  await withPublicationHost(served.out, async origin => {
    const response = await fetch(new URL('/gone', origin));
    assert.equal(await response.text(), readFileSync(join(served.out, row.document), 'utf8'));
  });
}, 60000);

test('an encoded path opens its discovered head document', async () => {
  const served = publishSite('encoded-head', `routes nav
  home "/" render=build
  item "/items/:id" render=request
component App
  view
    column
      head title="Catalog"
      link href=path("item", "one")
        text "Known item"
      if top(nav).name == "item"
        text top(nav).params.id
`, true);
  const rows = JSON.parse(readFileSync(join(served.out, 'routes.json')));
  const entry = rows.find(row => row.url === '/items/one');
  assert.equal(entry.head_path, true);
  const generic = rows.find(row => row.pattern === '/items/:id');
  const bytes = readFileSync(join(served.out, entry.document), 'utf8');
  const sample = readFileSync(join(served.out, generic.document), 'utf8');
  assert.match(bytes, />one</);
  assert.notEqual(bytes, sample);
  await withPublicationHost(served.out, async origin => {
    assert.equal(await (await fetch(new URL('/items/one', origin))).text(), bytes);
    assert.equal(await (await fetch(new URL('/it%65ms/two', origin))).text(), sample);
    const encoded = await fetch(new URL('/it%65ms/one', origin));
    assert.equal(encoded.status, 200);
    assert.equal(await encoded.text(), bytes);
    assert.equal((await fetch(new URL('/items%2Fone', origin))).status, 404);
  });
}, 60000);

// Serves a site with each cold document's own policy; `reply` may answer a chunk, `seed` may
// change a document and `press` the press loader, and a changed document is then served under
// the policy of its own inline scripts. A walk starts once the press loader's door is open.
async function walk(engine, reply, steps, {served = site, seed, press, waitUntil = 'load', violations = true, init, ready = waitUntil !== 'commit'} = {}) {
  const pressed = press && seedPress(served.out, press), loader = pressModule(served.out);
  const policy = served.regions.policies['index.html'];
  assert.match(policy, /^script-src 'self'( 'sha256-[^']+'){2,}( blob:)?; worker-src 'none'; object-src 'none'; base-uri 'none'; frame-ancestors 'self'$/);
  const digests = text => text.match(/'sha256-[^']+'/g).sort();
  for (const [file, recorded] of Object.entries(served.regions.policies)) {
    const html = readFileSync(join(served.out, file), 'utf8');
    assert.deepEqual(digests(policyOf(html)), digests(recorded), 'the recorded policy names exactly the inline scripts');
  }
  const requests = [];
  const server = Bun.serve({hostname: '127.0.0.1', port: 0, async fetch(request) {
    const path = new URL(request.url).pathname;
    requests.push(path);
    const custom = await reply?.(path, requests);
    if (custom) return custom;
    if (path.startsWith('/regions/')) {
      const body = pressed?.path === path ? pressed.body : Bun.file(join(served.out, path));
      return new Response(body, {headers: {'content-type': 'text/javascript'}});
    }
    const file = path === '/' ? 'index.html' : path.slice(1) + '/index.html';
    const html = readFileSync(join(served.out, file), 'utf8'), recorded = served.regions.policies[file];
    const body = pressed ? pressed.seal(seed ? seed(html) : html) : seed ? seed(html) : html;
    return new Response(body, {
      headers: {'content-type': 'text/html', 'content-security-policy':
        body !== html ? policyOf(body, (recorded ?? policy).includes(' blob:')) : recorded ?? policy},
    });
  }});
  const browser = await suiteBrowser(engine, engines[engine]);
  const page = await browser.newPage();
  try {
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    if (init) await page.addInitScript(init);
    await page.addInitScript(countDoors);
    await page.addInitScript(() => {
      self.violations = [];
      addEventListener('securitypolicyviolation', e => self.violations.push(e.violatedDirective));
    });
    await page.goto(server.url.href, {waitUntil});
    await page.getByTestId('open').waitFor();
    const counted = () => requests.filter(p => p.startsWith('/regions/')).length;
    if (ready) {
      await page.waitForFunction(() => self.doors > 0);
      // A shared publication's boot verifies its URL module before the press loader.
      const shared = importMap(readFileSync(join(served.out, 'index.html'), 'utf8')).imports['regions/url'];
      assert.deepEqual(requests.filter(p => p.startsWith('/regions/')), shared ? [shared, loader] : [loader],
        'a cold load requests its press loader once, after its map, and no chunk');
    }
    await steps({page, counted, requests});
    if (violations) assert.deepEqual(await page.evaluate(() => self.violations), [], engine + ' policy violations');
    return errors;
  } finally {
    await browser.close();
    server.stop(true);
  }
}

async function follow(page, testId, shown) {
  await page.getByTestId(testId).click();
  await page.getByTestId(shown).waitFor({timeout: 5000});
}

for (const engine of Object.keys(engines)) {
  test(engine + ' walks a first navigation, a second route and a revisit under the strict policy', async () => {
    await walk(engine, undefined, async ({page, counted}) => {
      await page.getByTestId('increment').click();
      await follow(page, 'open', 'item');
      assert.equal(counted(), 1 + 3, 'the press loader, then continuation, destination and source template');
      await follow(page, 'about-link', 'about');
      assert.equal(counted(), 1 + 4, 'one template for a new route');
      await follow(page, 'item-link', 'item');
      assert.equal(counted(), 1 + 4, 'a revisit requests nothing');
      assert.equal(await page.getByTestId('count').textContent(), '1');
      assert.equal(new URL(page.url()).pathname, '/items/one');
    });
  }, 60000);

  test(engine + ' refuses a tampered chunk', async () => {
    const item = site.regions.templates.item;
    const tampered = readFileSync(join(site.out, item), 'utf8') + ';self.tampered=1;';
    await walk(engine, path => path === item
      ? new Response(tampered, {headers: {'content-type': 'text/javascript'}}) : undefined,
    async ({page}) => {
      await page.getByTestId('open').click({noWaitAfter: true});
      await page.waitForTimeout(500);
      assert.equal(await page.evaluate(() => self.tampered), undefined, 'tampered bytes never run');
      assert.equal(await page.getByTestId('item').count(), 0, 'the tampered route is not shown');
    });
  }, 60000);

  test(engine + ' recovers from a failed chunk on the next navigation', async () => {
    // The press warm fails and so does the one retry the click makes; the module map
    // keeps no failure, so the next navigation fetches the chunk again and arrives.
    const item = site.regions.templates.item;
    let failed = 0;
    await walk(engine, path => path === item && failed++ < 2 ? new Response('no', {status: 500}) : undefined,
    async ({page, requests}) => {
      await page.getByTestId('open').click({noWaitAfter: true});
      await page.waitForTimeout(500);
      assert.equal(await page.getByTestId('item').count(), 0, 'the failed load does not arrive');
      assert.equal(new URL(page.url()).pathname, '/');
      assert.equal(await page.evaluate(() => navigation.transition), null, 'the failed navigation has ended');
      // WebKit's driver keeps waiting on the failed intercepted navigation before any locator
      // action, though the page has ended it; raw input presses the link as a person does.
      const box = await page.evaluate(() => document.querySelector('[data-testid=open]').getBoundingClientRect().toJSON());
      await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
      await page.getByTestId('item').waitFor({timeout: 5000});
      assert.equal(requests.filter(p => p === item).length, 3, 'the failed chunk is fetched again');
    });
  }, 60000);
}

// A chunk's specifier resolves only through the import map that follows the boot. A press
// made before the document is parsed (here, while the map is held) imports nothing: the door
// leaves it to the browser, which loads the destination document. With no map, nothing loads.
function streamed(served, held) {
  const html = readFileSync(join(served.out, 'index.html'), 'utf8');
  const at = html.indexOf('<script type="importmap">');
  assert.ok(at > 0 && html.indexOf('<script type="importmap">', at + 1) < 0, 'one import map');
  const bytes = new TextEncoder();
  return new Response(new ReadableStream({async start(controller) {
    controller.enqueue(bytes.encode(html.slice(0, at)));
    await held.promise;
    controller.enqueue(bytes.encode(html.slice(at)));
    controller.close();
  }}), {headers: {'content-type': 'text/html', 'content-security-policy': served.regions.policies['index.html']}});
}
for (const engine of Object.keys(engines)) {
  test(engine + ' imports nothing for a press made while the import map is held', async () => {
    const held = Promise.withResolvers();
    const destination = '<!doctype html><title>Item</title><link rel="icon" href="data:,"><p data-testid="item">Item document</p>';
    try {
      await walk(engine, path => path === '/' ? streamed(site, held)
        : path === '/items/one' ? new Response(destination, {headers: {'content-type': 'text/html'}}) : undefined,
      async ({page, counted, requests}) => {
        const box = await page.evaluate(() => document.querySelector('[data-testid=open]').getBoundingClientRect().toJSON());
        await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
        for (let tries = 0; !requests.includes('/items/one'); tries++) {
          assert.ok(tries < 50, 'the browser loads the destination document');
          await new Promise(resolve => setTimeout(resolve, 100));
        }
        held.resolve();
        await page.waitForURL(url => new URL(url).pathname === '/items/one', {timeout: 5000});
        assert.equal(counted(), 0, 'no chunk is imported before the map');
      }, {waitUntil: 'commit', violations: false});
    } finally { held.resolve(); }
  }, 60000);

  // Without the map the press loader's import fails before any fetch, so the press is left to
  // the browser as a document load.
  test(engine + ' loads nothing without the import map', async () => {
    const destination = '<!doctype html><title>Item</title><link rel="icon" href="data:,"><p data-testid="item">Item document</p>';
    await walk(engine, path => path === '/items/one' ? new Response(destination, {headers: {'content-type': 'text/html'}}) : undefined,
    async ({page, counted}) => {
      await page.getByTestId('open').click();
      await page.waitForURL(url => new URL(url).pathname === '/items/one', {timeout: 5000});
      assert.equal(counted(), 0, 'no chunk is requested');
      assert.equal(await page.getByTestId('item').textContent(), 'Item document', 'the press loads a document');
    }, {seed: html => html.replace(/<script type="importmap">[^<]*<\/script>/, ''), ready: false});
  }, 60000);

  // A warm that fails after its navigation was aborted starts no second load.
  test(engine + ' starts no retry for an aborted navigation whose warm fails late', async () => {
    const item = site.regions.templates.item, held = Promise.withResolvers();
    try {
      await walk(engine, path => path === item ? held.promise.then(() => new Response('no', {status: 500})) : undefined,
      async ({page, requests}) => {
        await page.evaluate(() => {
          self.aborted = 0;
          navigation.addEventListener('navigate', e => e.signal.addEventListener('abort', () => aborted++));
        });
        await page.getByTestId('open').click({noWaitAfter: true});
        await page.waitForTimeout(200);
        assert.equal(requests.filter(p => p === item).length, 1, 'the click joins the press warm');
        await page.evaluate(() => navigation.navigate('#elsewhere'));
        await page.waitForFunction(() => self.aborted === 1);
        held.resolve();
        await page.waitForTimeout(500);
        assert.equal(requests.filter(p => p === item).length, 1, 'no retry starts for the aborted navigation');
        assert.equal(await page.getByTestId('item').count(), 0);
      });
    } finally { held.resolve(); }
  }, 60000);
}

const once = (html, anchor, value) => {
  assert.equal(html.split(anchor).length, 2, 'the seed has exactly one anchor');
  return html.replace(anchor, value);
};
test('the map check refuses a loader that imports chunks by address', () =>
  assert.rejects(() => walk('chromium', undefined, async ({page, counted}) => {
    await page.waitForFunction(() => self.doors > 0);
    const before = counted();
    await page.getByTestId('open').click({noWaitAfter: true});
    await page.waitForTimeout(500);
    assert.equal(counted() - before, 0, 'no chunk is requested');
  }, {seed: html => once(html.replace(/<script type="importmap">[^<]*<\/script>/, ''), 'const regionPress="regions/', 'const regionPress="/regions/'),
    press: text => once(text, '))):loadRegion(path);', "))):import('/'+path);"), ready: false}),
  /no chunk is requested/), 60000);
test('the cold-load check refuses a document that fetches its press loader twice', () =>
  assert.rejects(() => walk('chromium', undefined, async () => {}, {seed: html => {
    const [, path] = html.match(/const regionPress="(regions\/[^"]+)";/);
    return once(html, 'import(regionPress)', `import("/${path}?again").then(()=>import(regionPress))`);
  }}), /a cold load requests its press loader once/), 60000);
test('the late-failure check refuses a retry that ignores the abort', () =>
  assert.rejects(async () => {
    const item = site.regions.templates.item, held = Promise.withResolvers();
    try {
      await walk('chromium', path => path === item ? held.promise.then(() => new Response('no', {status: 500})) : undefined,
      async ({page, requests}) => {
        await page.getByTestId('open').click({noWaitAfter: true});
        await page.waitForTimeout(200);
        await page.evaluate(() => navigation.navigate('#elsewhere'));
        held.resolve();
        await page.waitForTimeout(500);
        assert.equal(requests.filter(p => p === item).length, 1, 'no retry starts for the aborted navigation');
      }, {press: text => once(text, 'warmed.catch(()=>(s.throwIfAborted(),loadRegion(path)))', 'warmed.catch(()=>loadRegion(path))')});
    } finally { held.resolve(); }
  }, /no retry starts for the aborted navigation/), 60000);

// A split document with a tab list carries the tab-key helper after its boot; its policy,
// read from the finished document, lets the helper run.
const tabsContract = contract.replace('    column\n', `    column
      row role="tablist"
        button role="tab" testId="first-tab"
          text "First"
        button role="tab" testId="second-tab"
          text "Second"
`);
let tabs;
for (const engine of Object.keys(engines)) {
  test(engine + ' runs the tab-key helper under the policy of a split document', async () => {
    tabs ??= publishSite('tabs', tabsContract);
    assert.ok(tabs.regions, 'the tab list app is split');
    const html = readFileSync(join(tabs.out, 'index.html'), 'utf8');
    assert.equal(policyOf(html).match(/'sha256-/g).length, 3, 'boot, map and the tab-key helper');
    await walk(engine, undefined, async ({page}) => {
      await page.getByTestId('first-tab').focus();
      await page.keyboard.press('ArrowRight');
      assert.equal(await page.evaluate(() => document.activeElement?.dataset.testid), 'second-tab');
      await follow(page, 'open', 'item');
    }, {served: tabs});
  }, 60000);
}
test('the tab-list check refuses a policy read before the helper was added', () =>
  assert.rejects(async () => {
    const tabs = publishSite('tabs-seed', tabsContract), policies = tabs.regions.policies;
    policies['index.html'] = policies['index.html'].replace(/ 'sha256-[^']+';/, ';');
    await walk('chromium', undefined, async () => {}, {served: tabs});
  }, /the recorded policy names exactly the inline scripts/), 120000);

// The loader's law (LLP 1177.022 §4.3): whatever the number of routes N, a cold load requests no
// chunk, the first navigation three (continuation, destination and source template), a new route
// one and a revisit none; and each press does the same bookkeeping (lookups and writes of maps
// and sets, and each callback visit of an array search or iteration, such as a route-table match)
// at every N and through a template that carries 256 members. Each extra route has its own view,
// and the first press, which the cold press loader handles, opens the last declared route.
// Counted at N = 8 and 64, through the 256-member template, and at N = 64 and 512 for a
// publication whose eight parameter routes share one URL module, with the publication and step
// times beside each count. The session router keeps
// a tab per root route: its stack reads search that list, and its moves copy it, mint its rows and
// match the destination against the route rows, once per route on each press. That work is the
// router's, logged and not bounded here.
const lawSites = new Map(), lawCounts = new Map();
let coldPress;
async function requestLaw(count, {press, shape = {}, name = 'routes-' + count} = {}) {
  if (!lawSites.has(name)) {
    const start = performance.now(), source = sized(contract, count, shape);
    const declared = [...source.matchAll(/^  (\w+) "([^"]*)" render=/gm)];
    assert.equal(declared.length, count, 'the fixture declares every route');
    lawSites.set(name, {...publishSite(name, source), last: declared.at(-1).slice(1),
      ms: Math.round(performance.now() - start)});
  }
  const served = lawSites.get(name);
  assert.equal(Object.keys(served.regions.templates).length, count, 'every route publishes a template');
  const mode = served.regions.shared_url ? 'shared' : 'base';
  assert.equal(mode === 'shared', !!shape.params, 'eight parameter routes share the URL module');
  const steps = [];
  await walk('chromium', undefined, async ({page, counted}) => {
    for (const [testId, shown, law, reason] of [
      // The cold press loader handles the first press, sent to the last declared route.
      ['first-last', 'last', 3, 'the first navigation requests three chunks'],
      ['last-item', 'item', 1, 'a new route requests one chunk'],
      ['about-link', 'about', 1, 'a further new route requests one chunk'],
      ['extra-link', 'extra', 1, 'a third new route requests one chunk'],
      ['extra-item', 'item', 0, 'a revisit requests no chunk'],
      ['about-link', 'about', 0, 'a second revisit requests no chunk'],
      ['last-link', 'last', 0, 'a revisit of the last declared route requests no chunk'],
    ]) {
      const before = counted(), start = performance.now();
      await page.evaluate(() => { self.counted = null; });
      await follow(page, testId, shown);
      await page.evaluate(() => new Promise(requestAnimationFrame));
      assert.equal(counted() - before, law, reason);
      if (shown === 'last') assert.equal(new URL(page.url()).pathname, served.last[1], 'opens ' + served.last[0]);
      steps.push({requests: counted() - before, work: await page.evaluate(() => self.counted),
        ms: Math.round(performance.now() - start)});
    }
  }, {served, press, init: countBookkeeping});
  console.info('LOADER_LAW', JSON.stringify({routes: count, ...shape, publishMs: served.ms, steps}));
  const work = steps.map(({work: {'router stack': stack, 'router visits': router, 'view patch': patch, ...loader}}) => loader);
  const patched = steps.map(({work}) => work['view patch'] ?? 0);
  // The shared URL module's loader verifies what it loads, so each loader has its own base.
  if (!lawCounts.has(mode)) lawCounts.set(mode, {work, patched});
  const base = lawCounts.get(mode);
  assert.deepEqual(work, base.work, 'each press does the same bookkeeping at every size');
  // The cold press loader's callback visits on the first press are the same in every
  // publication, shared or not, at 8, 64 and 512 routes.
  const visits = Object.fromEntries(Object.entries(work[0]).filter(([kind]) => kind.endsWith(' visits')));
  coldPress ??= visits;
  assert.deepEqual(visits, coldPress, 'the cold press visits as many callbacks at every size');
  // Patching keys each child it mounts or removes once or twice: the 255 members beyond the base
  // template's one cost at most 2 each, and nothing else grows.
  const members = (shape.members ?? 1) - 1;
  patched.forEach((n, i) => assert.ok(n <= base.patched[i] + 2 * members,
    `the view patch of step ${i + 1} grows only with the members it mounts (${n} > ${base.patched[i]} + 2 × ${members})`));
}
test('the loader does the same work at 8, 64 and 512 routes and through a 256-member template', async () => {
  for (const count of [8, 64]) await requestLaw(count);
  await requestLaw(64, {shape: {members: 256}, name: 'group-64'});
  for (const count of [64, 512]) await requestLaw(count, {shape: {params: 8}, name: 'shared-' + count});
}, 1800000);
test('the request law refuses a loader that loads each chunk twice', () =>
  assert.rejects(() => requestLaw(8, {press: html => {
    return once(html, '))):loadRegion(path);', "))):loadRegion(path).then(m=>import('/'+path+'?again').then(()=>m));");
  }}), /the first navigation requests three chunks/), 120000);
test('the work law refuses a press loader that scans the route rows', async () => {
  await requestLaw(8);
  await assert.rejects(() => requestLaw(64, {press: html => {
    return once(html, '=>targetFind(p)', '=>rows.find(([parts])=>parts?.length===p.length&&parts.every((s,i)=>s===null||s===decodeURIComponent(p[i])))');
  }}), /each press does the same bookkeeping at every size/);
}, 300000);
test('the work law refuses a loader that looks up every route on each press', async () => {
  await requestLaw(8);
  await assert.rejects(() => requestLaw(64, {press: html => {
    return once(html, 'if(!name||!resume&&need.some(([,p])=>held.has(p)))return;', 'if(!name||rows.filter(([,p])=>held.has(p)).length||!resume&&need.some(([,p])=>held.has(p)))return;');
  }}), /each press does the same bookkeeping at every size/);
}, 300000);

// Each loader selection runs under its own document's policy: the literal door (built by the
// CLI, as literal publications are), a navigate handler that redirects the first link, and a
// press whose routes share one template address.
const redirectContract = `routes nav
  home "/" render=build
  item "/items/:id" render=request
  other "/other" render=request

component App
  state count = 0
  action increment
    count = count + 1
  action redirect(url: string)
    nav = go(nav, "/other")
  view
    main navigationKey=\`\${top(nav).id}\` navigate=redirect
      if top(nav).name == "home"
        link href=path("item", "one") testId="open"
          text "Open item"
      if top(nav).name == "other"
        text "Other" testId="other"
      button press=increment testId="increment"
        text count.toString() testId="count"
`;
const singleContract = `routes nav
  home "/" render=build
  item "/items/:id" render=request
  other "/other/:id" render=request

component App
  state count = 0
  action increment
    count = count + 1
  view
    column
      link href=path("item", "one") testId="open"
        text "Open item"
      link href=path("other", "one") testId="other-link"
        text "Other"
      button press=increment testId="increment"
        text count.toString() testId="count"
      text "End" height=1800
`;
async function publishLiteral(name, text) {
  const cli = await publicationCLI(), app = join(work, name), out = join(work, name + '-site');
  mkdirSync(app);
  writeFileSync(join(app, 'app.contract'), text);
  writeFileSync(join(app, 'app.json'), readFileSync(join(fixture, 'app.json')));
  const run = Bun.spawnSync([cli, '--static-web', 'build', app, '--out', out, '--json'], {cwd: root});
  const result = JSON.parse(run.stdout.toString());
  assert.equal(result.exit_code, 0, JSON.stringify(result.findings));
  return {out, regions: result.result.regions};
}
// Each selection names the loader text its document must carry.
const selections = {
  literal: [() => publishLiteral('literal', literalSource({nested: true})),
    [['open', 'item', '/b', 3], ['home', 'count', '/', 0], ['open', 'item', '/b', 0], ['home', 'count', '/', 0]],
    html => html.includes('function regionFallback(')],
  redirect: [() => publishSite('redirect', redirectContract), [['open', 'other', '/other', 4]],
    html => html.includes('fetchCode') && html.includes('regionFallback') && !html.includes('precommitHandler')],
  single: [() => publishSite('single', singleContract),
    [['open', 'count', '/items/one', 2], ['other-link', 'count', '/other/one', 0]],
    html => html.includes("press('addEventListener')") && html.includes('],name];')],
};
for (const [name, [publish, steps, selected]] of Object.entries(selections)) {
  let served;
  for (const engine of Object.keys(engines)) {
    test(`${engine} walks the ${name} selection under the strict policy`, async () => {
      served ??= await publish();
      assert.ok(served.regions, 'the selection publishes deferred chunks');
      const loader = readFileSync(join(served.out, pressModule(served.out)), 'utf8');
      assert.ok(selected(loader), `the document's press loader is the ${name} loader`);
      await walk(engine, undefined, async ({page, counted}) => {
        await page.getByTestId('increment').click();
        for (const [testId, shown, path, law] of steps) {
          const before = counted();
          await page.getByTestId(testId).click();
          await page.waitForURL(url => new URL(url).pathname === path, {timeout: 5000});
          await page.getByTestId(shown).waitFor({timeout: 5000});
          assert.equal(counted() - before, law, `${testId} requests ${law} chunks`);
        }
        assert.deepEqual(await page.evaluate(() => [navigation.entries().length, document.querySelector('[data-testid=count]')?.textContent]),
          [steps.length + 1, '1'], 'the walk stays in one document and keeps its state');
      }, {served});
    }, 120000);
  }
}
