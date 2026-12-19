import {afterAll, beforeAll, describe, expect, test} from 'bun:test';
import {copyFileSync, existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {pathToFileURL} from 'node:url';
import * as barDriver from './bar-driver.mjs';
import {webPublisher} from './support/browser.mjs';

const BAR_DRIVER_PATH = resolve(import.meta.dir, 'bar-driver.mjs');
const PROFILE_NAME = 'chrome';
const BAR_PROFILE = {cpu_slowdown: 1};
const COUNTER_ROUTE = {
  name: 'counter',
  entry_url: '/',
  ready: 'increment',
  measures: ['inp'],
  interaction: [{op: 'tap', target: 'increment', measure: 'inp', outcome: 'counter-value', outcomes: ['counter-value']}],
};
const COUNTER_BAR = {route: [COUNTER_ROUTE], measures: {lcp: {samples: 1}}};

const ROUTES_APP = `routes nav
  home "/" render=build
  item "/items/:id" render=request
  about "/about" render=build

component App
  state count = 0
  action increment
    count = count + 1
  view
    column
      if top(nav).name == "home"
        link href=path("item", "one") testId="open"
          text "Open item"
      if top(nav).name == "item"
        text "Item" testId="item"
      if top(nav).name == "about"
        text "About" testId="about"
      button press=increment testId="increment"
        text count.toString() testId="counter-value"
`;

function once(source, from, to) {
  const parts = source.split(from);
  if (parts.length !== 2) {
    throw Error(`Expected exactly one mutation anchor (${parts.length - 1} found): ${from}`);
  }
  return parts[0] + to + parts[1];
}

describe('Chrome bar verifier', () => {
  let temp, publisher, releaseSite, devSite;

  function seededDriver(name, from, to) {
    const source = once(readFileSync(BAR_DRIVER_PATH, 'utf8'), from, to);
    // Resolve the driver's imports relative to its original directory.
    const path = join(temp, name + '.mjs');
    writeFileSync(path, source.replace(/from (['"])(\.[^'"]+)\1/g,
      (_, quote, spec) => `from ${JSON.stringify(new URL(spec, import.meta.url).href)}`));
    return import(pathToFileURL(path).href);
  }

  async function publish(mode) {
    const dir = mkdtempSync(join(temp, `routes-${mode}-`));
    const out = join(dir, 'site');
    copyFileSync('web/tests/route-loading/app.json', join(dir, 'app.json'));
    writeFileSync(join(dir, 'app.contract'), ROUTES_APP);
    const args = ['--static-web', 'build', dir, '--out', out, '--json'];
    if (mode === 'development') args.push('--dev');
    const cmd = Bun.spawn([publisher, ...args], {stdout: 'pipe', stderr: 'pipe'});
    const [stdout, stderr, status] = await Promise.all([
      new Response(cmd.stdout).text(),
      new Response(cmd.stderr).text(),
      cmd.exited,
    ]);
    expect(status, `static-web build failed (${mode}): ${stderr || stdout}`).toBe(0);
    const result = JSON.parse(stdout);
    const messages = (result.findings ?? []).map(f => f.message).join('\n');
    expect(result.findings ?? [], messages).toEqual([]);
    expect(existsSync(join(out, 'provenance.json')), `${mode} provenance.json`).toBe(mode === 'development');
    const html = readFileSync(join(out, 'index.html'), 'utf8');
    return {mode, out, html, press: html.match(/const regionPress="([^"]+)";/)?.[1]};
  }

  beforeAll(async () => {
    publisher = webPublisher();
    temp = mkdtempSync(resolve(tmpdir(), 'exact-web-verifier-'));
    releaseSite = await publish('release');
    devSite = await publish('development');
  }, 120000);

  afterAll(() => {
    if (temp) rmSync(temp, {recursive: true, force: true});
  });

  async function withSite(site, run) {
    const {server, files, requests} = barDriver.servePublication(site.out);
    try {
      return await run(files, server.url);
    } finally {
      await server.stop(true);
      const missing = requests.filter(path => path !== '/' && path !== '/favicon.ico' && !files.has(path.slice(1)));
      expect(missing, `${site.mode} missing files`).toEqual([]);
    }
  }

  async function withPage(url, run) {
    const page = await barDriver.pageFor(BAR_PROFILE);
    try {
      await barDriver.navigate(page, url.href, COUNTER_ROUTE.ready);
      return await run(page);
    } finally {
      await page.close();
    }
  }

  function responses(page) {
    const paths = [];
    for (const event of page.events) {
      if (event.method !== 'Network.responseReceived') continue;
      const {url, status} = event.params.response;
      expect(status, url).toBeLessThan(400);
      const path = new URL(url).pathname;
      if (path !== '/' && path !== '/favicon.ico') paths.push(path.slice(1));
    }
    return paths;
  }

  async function settled(page) {
    await page.evaluate('typeof regionPress === "string" ? import(regionPress).then(() => true) : true');
    expect(await page.evaluate('bar.errors')).toEqual([]);
    return responses(page);
  }

  test('unhandled rejections invalidate pointer and keyboard measurements', async () => {
    await withSite(releaseSite, async (files, url) => {
      const fault = `<script>addEventListener('click', () => Promise.reject(Error('rejected on press')),
        {capture:true, once:true})</script>`;
      files.set('index.html', Buffer.from(releaseSite.html + fault));
      for (const keyboard of [false, true]) {
        const kind = keyboard ? 'keyboard' : 'pointer';
        await expect(barDriver.inputPair(COUNTER_ROUTE, BAR_PROFILE, url, keyboard))
          .rejects.toThrow(`counter/${kind}-cold: page error: rejected on press`);
      }
    });
  }, 30000);

  test('a tampered release module fails integrity and invalidates the receipt', async () => {
    const {html, press} = releaseSite;
    expect(press).toBeTruthy();
    const map = html.match(/<script type="importmap">([\s\S]*?)<\/script>/);
    const {imports, integrity} = JSON.parse(map[1]);
    expect(integrity['/' + press]).toMatch(/^sha256-/);

    await withSite(releaseSite, async (files, url) => {
      await withPage(url, async page => {
        expect(await settled(page)).toContain(press);
        const document = await page.evaluate('bar.id');
        await barDriver.input(page, 'open', false);
        await barDriver.until(page, `location.pathname === '/items/one' && !!${barDriver.selector('item')}`);
        expect(await page.evaluate('bar.id')).toBe(document);
        expect(await page.evaluate('bar.errors')).toEqual([]);
      });

      files.set(press, Buffer.from(files.get(press) + '\nself.tamperedRegion = true;'));
      await withPage(url, async page => {
        await barDriver.until(page, 'self.tamperedRegion || bar.errors.length');
        expect(responses(page)).toContain(press);
        expect(await page.evaluate('!!self.tamperedRegion')).toBe(false);
        const sample = await barDriver.readVitals(page);
        expect(sample.errors).toHaveLength(1);
        expect(sample.errors[0]).toContain('Failed to fetch dynamically imported module');
        expect(sample.errors[0]).toContain(press);
        const bar = {...COUNTER_BAR, route: [{...COUNTER_ROUTE, measures: ['lcp']}]};
        const reading = [{route: 'counter', profile: PROFILE_NAME, samples: [sample]}];
        expect(barDriver.validateCoverage(bar, [PROFILE_NAME], reading))
          .toEqual([`counter/${PROFILE_NAME}: page error: ${sample.errors[0]}`]);
      });

      const unpinned = once(html, map[0], `<script type="importmap">${JSON.stringify({imports})}</script>`);
      files.set('index.html', Buffer.from(unpinned));
      await withPage(url, async page => {
        await barDriver.until(page, 'self.tamperedRegion || bar.errors.length');
        expect(responses(page)).toContain(press);
        expect(await page.evaluate('bar.errors')).toEqual([]);
        expect(await page.evaluate('self.tamperedRegion')).toBe(true);
      });
    });
  }, 30000);

  const defects = [
    {
      name: 'outcome',
      corrupt(input) { input.outcome = false; },
      failure: 'missing presented outcome',
      guard: 'if (!input.outcome) failures.push(`${label}: missing presented outcome`);',
    },
    {
      name: 'timing',
      corrupt(input) { input.event_count = 0; },
      failure: 'missing Event Timing',
      guard: 'if (!input.event_count || !Number.isFinite(input.duration)) failures.push(`${label}: missing Event Timing`);',
    },
    {
      name: 'trace',
      corrupt(input) { input.actions[0].next = null; },
      failure: 'counter-value: missing trace from the writing event to presentation',
      guard: 'else if (!action.event || !Number.isFinite(action.boundaries) || action.next == null) {',
      replacement: 'else if (false) {',
    },
  ];

  for (const mode of ['release', 'development']) {
    test(`${mode} receipts require presentation evidence and enforce the byte ceiling`, async () => {
      const site = mode === 'release' ? releaseSite : devSite;
      await withSite(site, async (files, url) => {
        const {vitals, observed} = await withPage(url, async page => {
          const observed = await settled(page);
          const vitals = await barDriver.readVitals(page, {navigation: true});
          expect(vitals.errors).toEqual([]);
          return {vitals, observed};
        });
        const pointer = await barDriver.inputPair(COUNTER_ROUTE, BAR_PROFILE, url, false, settled);
        const keyboard = await barDriver.inputPair(COUNTER_ROUTE, BAR_PROFILE, url, true, settled);
        const sample = {...vitals, interactions: [...pointer.interactions, ...keyboard.interactions]};
        const reading = [{route: 'counter', profile: PROFILE_NAME, samples: [sample]}];
        expect(barDriver.validateCoverage(COUNTER_BAR, [PROFILE_NAME], reading)).toEqual([]);

        for (const {name, corrupt, failure, guard, replacement} of defects) {
          const deficient = structuredClone(reading);
          corrupt(deficient[0].samples[0].interactions[0]);
          expect(barDriver.validateCoverage(COUNTER_BAR, [PROFILE_NAME], deficient))
            .toEqual([`counter/${PROFILE_NAME}/pointer-cold/1: ${failure}`]);
          const unchecked = await seededDriver(`${mode}-${name}`, guard, replacement ?? '');
          expect(unchecked.validateCoverage(COUNTER_BAR, [PROFILE_NAME], deficient)).toEqual([]);
        }

        const closure = barDriver.closureFiles(files, 'index.html', url, observed);
        const bytes = barDriver.measureBytes(files, closure);
        if (mode === 'release') {
          expect(observed).toContain(site.press);
          expect(closure).toContain(site.press);
          expect(bytes.raw).toBeGreaterThan(files.get('index.html').length);
        }
        expect(bytes.raw).toBeGreaterThan(0);
        expect(barDriver.checkReading(bytes, bytes)).toEqual([]);
        files.set('index.html', Buffer.concat([files.get('index.html'), Buffer.from(' ')]));
        const grown = barDriver.measureBytes(files, closure);
        expect(grown.raw).toBe(bytes.raw + 1);
        expect(barDriver.checkReading(grown, bytes)).toContain('raw exceeds ceiling');
        const unchecked = await seededDriver(`${mode}-bytes`, 'reading[key]>limits[key]', 'false');
        expect(unchecked.checkReading(grown, bytes)).toEqual([]);
      });
    }, 30000);
  }

  test('an invisible counter update cannot count as a presented outcome', async () => {
    await withSite(releaseSite, async (files, url) => {
      const html = once(releaseSite.html, 'data-testid="counter-value">', 'data-testid="counter-value" style="opacity:0">');
      files.set('index.html', Buffer.from(html));
      const press = driver => driver.inputPair(COUNTER_ROUTE, BAR_PROFILE, url, false, settled);
      const refusal = await press(barDriver).catch(error => error);
      expect(refusal).toBeInstanceOf(Error);
      expect(refusal.message).toMatch(/^Deadline: .*checkVisibility/);
      const detail = JSON.parse(refusal.message.slice(refusal.message.lastIndexOf('; ') + 2));
      expect(detail.errors).toEqual([]);
      const lines = detail.body.split(/\r?\n/).map(line => line.trim());
      expect(lines).toContain('1');
      expect(lines).not.toContain('0');

      const unchecked = await seededDriver('visibility',
        'const visible = outcomes.map(region => `${selector(region)}?.checkVisibility({opacityProperty:true,visibilityProperty:true})`);',
        'const visible = [];');
      const {interactions} = await press(unchecked);
      expect(interactions.map(input => input.outcome)).toEqual([true, true]);
      expect(unchecked.inputVerdict(COUNTER_ROUTE, PROFILE_NAME, [{interactions}]).failures).toEqual([]);
      console.info('seed refused: bar-verifier-accepts-invisible-outcome :: bar verifier accepted invisible counter outcome in Chrome (release)');
    });
  }, 30000);
});
