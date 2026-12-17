import {expect, test} from 'bun:test';
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {resolve} from 'node:path';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {webPublisher} from './support/browser.mjs';

const root = resolve(import.meta.dir, '../..');
const fixture = name => readFileSync(resolve(import.meta.dir, 'fixtures/viewport', name + '.contract'), 'utf8');

async function publications(source, manifest, run) {
  const app = mkdtempSync(resolve(tmpdir(), 'exact-viewport-'));
  let site, browser, server;
  try {
    writeFileSync(resolve(app, 'app.contract'), source);
    writeFileSync(resolve(app, 'app.json'), JSON.stringify({name:'Viewport', app:{id:'dev.exact.viewport',name:'Viewport'}, ...manifest}));
    server = Bun.serve({hostname:'127.0.0.1', port:0, fetch(request) {
      const path = new URL(request.url).pathname;
      return new Response(Bun.file(resolve(site, path === '/' ? 'index.html' : path.slice(1))));
    }});
    browser = await suiteBrowser();
    for (const development of [false, true]) {
      site = resolve(app, development ? 'development' : 'release');
      const p = Bun.spawnSync([webPublisher(process.env.EXACT_BIN), '--static-web', 'build', app,
        '--out', site, ...(development ? ['--dev'] : [])], {cwd:root});
      expect(p.exitCode, p.stdout.toString()+p.stderr.toString()).toBe(0);
      const page = await browser.newPage({reducedMotion:'no-preference'});
      try { await run(page, server.url.href, site, development); } finally { await page.close(); }
    }
  } finally { await browser?.close(); server?.stop(true); rmSync(app,{recursive:true,force:true}); }
}

test('world and platform observations stay mounted alongside a declared fetch', async () => {
  await publications(fixture('world'), {worlds:{world:'exact-game-vector-swarm'}}, async (page, url) => {
    const requests = [];
    await page.route('https://viewport.example/**', route => {
      requests.push(route.request().url());
      return route.fulfill({json:'ready'});
    });
    await page.addInitScript(() => {
      globalThis.mounts = [];
      globalThis.exact = {gpu:{
        surface: (id, name) => mounts.push([id,name]), destroy: id => mounts.push(['destroy',id]),
      }};
    });
    await page.goto(url);
    await page.waitForFunction(() => document.querySelector('[data-testid=reply]')?.textContent === 'ready' && mounts.length === 1);
    const original = await page.evaluate(() => [...mounts]);
    expect(original[0][1]).toBe('world');
    await page.evaluate(() => exact.surfaceRecord('world', '{"time":23}'));
    expect(await page.getByTestId('hud').textContent()).toBe('23');
    await page.emulateMedia({reducedMotion:'reduce'});
    await page.waitForFunction(() => getComputedStyle(document.querySelector('[data-testid=card]')).transitionDuration === '0s');
    await page.emulateMedia({reducedMotion:'no-preference'});
    await page.waitForFunction(() => getComputedStyle(document.querySelector('[data-testid=card]')).transitionDuration === '0.11s');
    expect(await page.evaluate(() => mounts)).toEqual(original);
    expect(requests).toEqual(['https://viewport.example/label']);
  });
}, 30000);

test('both scope retirement paths release the removed row’s nested viewport cache', async () => {
  for (const labels of [0, 44]) {
    // This page selects fast cleanup in release with local state and at least 48 nodes.
    const source = fixture('keyed-motion') + '      text "x"\n'.repeat(labels);
    await publications(source, {}, async (page, url, site, development) => {
      const file = resolve(site, 'index.html');
      const html = readFileSync(file, 'utf8');
      expect(html.includes('function scopeRetire(old,next){if(!old)')).toBe(labels === 44 && !development);
      const mark = 'const viewportRegions=new Map(),viewportJournals=[];';
      expect(html.split(mark).length).toBe(2);
      writeFileSync(file, html.replace(mark, mark+'globalThis.liveRegions=()=>[...viewportRegions.keys()].sort();'));
      await page.goto(url);
      const select = name => page.getByRole('button',{name,exact:true}).click();
      const keys = () => page.evaluate(() => liveRegions());
      await select('a');
      expect(await page.getByTestId('selected').textContent()).toBe('a');
      const before = await keys();
      expect(before.length).toBe(3);
      await page.emulateMedia({reducedMotion:'reduce'});
      await page.waitForFunction(() => getComputedStyle([...document.querySelectorAll('button')].find(b => b.textContent === 'b')).transitionDuration === '0s');
      await select('b');
      expect(await page.getByTestId('selected').textContent()).toBe('b');
      await select('Count b 0');
      await select('Remove');
      expect(await page.getByRole('button',{name:'Count b 1',exact:true}).count()).toBe(1);
      expect(await page.getByRole('button',{name:'a',exact:true}).count()).toBe(0);
      const after = await keys();
      expect(after.length).toBe(before.length - 1);
      expect(after.every(key => before.includes(key))).toBe(true);
    });
  }
}, 30000);

test('a recycled shelf keeps the books from a component shared with the header', async () => {
  await publications(fixture('shared-shelves'), {}, async (page, url) => {
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(url);
    const list = page.getByTestId('shelves');
    const row = shelf => list.locator(`[aria-posinset="${shelf + 1}"]`);
    const pick = async shelf => {
      const kept = await row(shelf).getByRole('button', {name:`Book ${shelf}.2`}).evaluate(button => {
        button.click();
        return button.isConnected;
      });
      expect(await page.getByTestId('picked').textContent()).toBe(`${shelf}.2`);
      expect(kept).toBe(true);
      expect(await row(shelf).getByText(`Book ${shelf}.4`).count()).toBe(0);
    };
    await pick(0);
    const slots = await list.evaluateHandle(node => new Set(node.querySelectorAll('[role=listitem]')));
    expect(await row(13).count()).toBe(0);
    for (const shelf of [13, 0]) {
      await list.evaluate((node, y) => new Promise(resolve => {
        node.addEventListener('scroll', () => requestAnimationFrame(resolve), {once:true});
        requestAnimationFrame(() => { node.scrollTop = y; });
      }), shelf * 100);
      expect(errors).toEqual([]);
      const books = row(shelf).locator('[data-testid=books] > *');
      expect(await books.allTextContents()).toEqual([1,2,3,4].map(book => `Book ${shelf}.${book}`));
      expect(await row(shelf).evaluate((node, slots) => slots.has(node), slots)).toBe(true);
      expect(await row(shelf).evaluate(node => node.firstElementChild.offsetHeight)).toBe(100);
      await pick(shelf);
    }
  });
}, 30000);

test('a page without a canvas observes fractional display density independently of its width', async () => {
  const source = fixture('pixel-ratio');
  await publications(source, {}, async (page, url) => {
    await page.addInitScript(() => {
      const match = window.matchMedia.bind(window), listeners = new Map();
      window.matchMedia = query => {
        const media = match(query);
        if (!query.startsWith('(resolution:')) return media;
        const callbacks = new Set();
        listeners.set(media, callbacks);
        const add = media.addEventListener.bind(media), remove = media.removeEventListener.bind(media);
        media.addEventListener = (kind, callback, options) => {
          if (kind === 'change') callbacks.add(callback);
          return add(kind, callback, options);
        };
        media.removeEventListener = (kind, callback, options) => {
          if (kind === 'change') callbacks.delete(callback);
          return remove(kind, callback, options);
        };
        return media;
      };
      globalThis.resolutionListeners = () => [...listeners.values()].reduce((n, set) => n + set.size, 0);
    });
    const cdp = await page.context().newCDPSession(page);
    const density = async deviceScaleFactor => {
      await cdp.send('Emulation.setDeviceMetricsOverride', {
        width:700, height:420, deviceScaleFactor, mobile:false,
      });
      // Headless metrics update the window value before Chromium reevaluates media queries.
      await cdp.send('Emulation.setEmulatedMedia', {features:[{name:'resolution', value:deviceScaleFactor+'dppx'}]});
    };
    await density(1.5);
    await page.goto(url);
    for (const ratio of [1.5, 2.25, 1.75]) {
      await density(ratio);
      await page.waitForFunction(ratio => document.querySelector('[data-testid=ratio]')?.textContent === String(ratio), ratio, {timeout:5000});
      expect(await page.getByTestId('width').textContent()).toBe('700');
      expect(await page.getByTestId('optional').textContent()).toBe(String(ratio));
      expect(await page.evaluate(() => resolutionListeners())).toBe(1);
    }
    await page.evaluate(() => dispatchEvent(new PageTransitionEvent('pagehide')));
    expect(await page.evaluate(() => resolutionListeners())).toBe(0);
    await density(3);
    expect(await page.getByTestId('ratio').textContent()).toBe('1.75');
  });
  const widthOnly = source.split('\n').filter(line => !line.includes('testId="ratio"') && !line.includes('testId="optional"')).join('\n');
  await publications(widthOnly, {}, async (page, url, site) => {
    const html = readFileSync(resolve(site, 'index.html'), 'utf8');
    expect(html).not.toContain('watchViewportResolution');
    await page.goto(url);
    await page.waitForFunction(() => Number(document.querySelector('[data-testid=width]').textContent) === window.innerWidth);
  });
}, 30000);
