import { afterAll, beforeAll, expect, test } from 'bun:test';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createServer } from 'node:http';
import { extname, resolve } from 'node:path';
import { networkInterfaces } from 'node:os';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';
import { serveStatic } from '../../../web/serve/serve.mjs';
import { site } from '../constants/site.ts';
import { markdownHeadings } from '../tools/markdown-headings.ts';
import { registerFragmentLinkTests } from './fragment-links.mjs';
import { registerAgentPillTests } from './agent-pill.mjs';
import { registerArticleLayoutTests } from './article-layout.mjs';
import { registerBottomDividerTests } from './bottom-dividers.mjs';
import { registerSidebarShadowTests } from './sidebar-shadow.mjs';
import { registerScrollbarLayoutTests } from './scrollbar-layout.mjs';
import { registerDocsRouteTests } from './docs-routes.mjs';
import { registerVersioningTests } from './versioning.mjs';
import { registerWebMcpTests } from './webmcp.mjs';
import { registerLandingArtTests } from './landing-art.mjs';

const STATE_PREFIX = 'dev.exact.docs:';
const dist = resolve(import.meta.dir, '../dist');
let browser, server, origin;

async function pollUntil(read, check, { bound = 5000, interval = 25 } = {}) {
  let last;
  for (const end = Date.now() + bound; ; ) {
    last = await read();
    if (check(last)) return last;
    if (Date.now() >= end) return last;
    await new Promise(resolve => setTimeout(resolve, interval));
  }
}

function distHasTarget(pathname) {
  if (pathname === '/') return true;
  let rel;
  try {
    rel = decodeURIComponent(pathname).slice(1);
  } catch {
    return false;
  }
  if (!rel || rel.includes('..') || rel.includes('\\')) return false;
  const exact = resolve(dist, rel);
  if (existsSync(exact) && statSync(exact).isFile()) return true;
  const dirIndex = resolve(dist, rel.replace(/\/$/, ''), 'index.html');
  return existsSync(dirIndex) && statSync(dirIndex).isFile();
}

function serveDist(request, response) {
  const { pathname } = new URL(request.url ?? '/', 'http://127.0.0.1');
  if (!distHasTarget(pathname) && !extname(pathname) && /(?:text\/html|\*\/\*|^$)/.test(request.headers.accept ?? '')) {
    const body = readFileSync(resolve(dist, '404.html'));
    response.writeHead(404, { 'content-type': 'text/html; charset=utf-8', 'content-length': body.length });
    response.end(request.method === 'HEAD' ? undefined : body);
    return;
  }
  return serveStatic(dist, request, response);
}

beforeAll(async () => {
  if (!existsSync(resolve(dist, 'llms.txt'))) throw new Error('run bun run build in docs/site before the browser tests');
  server = createServer((request, response) => serveDist(request, response));
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  origin = `http://127.0.0.1:${server.address().port}`;
  browser = await suiteBrowser();
});

afterAll(async () => {
  await browser?.close();
  server?.closeAllConnections();
  await new Promise(resolve => server ? server.close(resolve) : resolve());
});

async function visit(page, path, interactive = true) {
  await page.goto(origin + path);
  if (interactive) await page.waitForSelector('html[data-boot-ms]');
  await page.evaluate(() => document.fonts.ready);
}

async function withPage(options, run) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, ...options });
  context.setDefaultTimeout(15000);
  try { await run(await context.newPage()); } finally { await context.close(); }
}

async function headingInView(page, testId = 'h-routes-with-parameters') {
  await page.waitForFunction(id => {
    const el = document.querySelector(`[data-testid="${id}"]`);
    if (!el) return false;
    const box = el.getBoundingClientRect();
    return box.top >= 0 && box.bottom <= innerHeight;
  }, testId);
}

registerFragmentLinkTests({ visit, withPage, headingInView });
registerVersioningTests({ visit, withPage });

test('a fragment survives initial page activation', () => withPage({}, async page => {
  await page.clock.install();
  await visit(page, '/docs/start-site#routes-with-parameters');
  await page.clock.runFor(350);
  await headingInView(page);
}));

test('the document scrolls the article under the fixed sidebar, a page opened from it starts at its top, and Back and Forward return to their places', () => withPage({}, async page => {
  await visit(page, '/docs/start-site');
  const sidebar = await page.getByTestId('sidebar-shown').boundingBox();
  await page.mouse.move(700, 500);
  await page.mouse.wheel(0, 1500);
  await page.waitForFunction(() => scrollY === 1500);
  expect(await page.getByTestId('sidebar-shown').boundingBox()).toEqual(sidebar);
  await page.getByTestId('nav-startHere').click();
  await page.waitForURL('**/docs/start');
  await page.getByTestId('crumb-current').filter({ hasText: 'Run your first Exact app' }).waitFor();
  expect(await page.evaluate(() => scrollY)).toBe(0);
  await page.evaluate(() => scrollTo(0, 60));
  await page.waitForFunction(() => scrollY === 60);
  await page.goBack();
  await page.waitForFunction(() => location.pathname === '/docs/start-site' && scrollY === 1500);
  await page.goForward();
  await page.waitForFunction(() => location.pathname === '/docs/start' && scrollY === 60);
}));

test('Back to a page opened at a fragment returns to where it was left', () => withPage({}, async page => {
  await visit(page, '/docs/start-site#routes-with-parameters');
  await headingInView(page);
  await page.evaluate(async () => {
    scrollTo(0, 650);
    for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
  });
  await page.getByTestId('nav-startHere').click();
  await page.waitForURL('**/docs/start');
  await page.getByTestId('crumb-current').filter({ hasText: 'Run your first Exact app' }).waitFor();
  await page.goBack();
  await page.waitForFunction(() => location.pathname === '/docs/start-site' && location.hash === '#routes-with-parameters' && scrollY === 650);
  expect(await page.evaluate(async () => {
    for (let i = 0; i < 10; i++) await new Promise(requestAnimationFrame);
    return scrollY;
  })).toBe(650);
}));

for (const interactive of [true, false]) test(`at a phone's width a fragment opens its heading below the top bar ${interactive ? 'after activation' : 'without JavaScript'}`, () => withPage({ viewport: { width: 390, height: 844 }, javaScriptEnabled: interactive }, async page => {
  await visit(page, '/docs/start-site#routes-with-parameters', interactive);
  const below = async () => {
    const bar = await page.locator('header').boundingBox(), heading = await page.getByTestId('h-routes-with-parameters').boundingBox();
    return [Math.round(heading.y - (bar.y + bar.height)) >= 0, heading.y < bar.y + bar.height + 8];
  };
  expect(await pollUntil(below, ([clear, close]) => clear && close, { bound: 5000 })).toEqual([true, true]);
}));

test('the main container keeps equal top, right and bottom margins in the wide layout, and fragments clear its top border', () => withPage({}, async page => {
  await visit(page, '/docs/start-site#routes-with-parameters');
  const read = () => page.evaluate(() => {
    const frame = document.querySelector('[data-testid="page-frame"]').getBoundingClientRect();
    const heading = document.querySelector('[data-testid="h-routes-with-parameters"]').getBoundingClientRect();
    return {
      margins: [Math.round(frame.top), Math.round(document.documentElement.getBoundingClientRect().right - frame.right), Math.round(innerHeight - frame.bottom)],
      headingClear: Math.round(heading.top - (frame.top + 1)) >= 0,
      scrollPaddingTop: getComputedStyle(document.documentElement).scrollPaddingTop,
    };
  });
  expect(await pollUntil(read, ({ headingClear }) => headingClear, { bound: 5000 })).toEqual({
    margins: [16, 16, 16],
    headingClear: true,
    scrollPaddingTop: '17px',
  });
  await page.getByTestId('sidebar-hide').click();
  await page.waitForFunction(() => Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left) === 56);
  expect((await read()).margins).toEqual([16, 16, 16]);
}));

test('in landscape the sidebar and its rail keep their controls clear of the left safe area', () => withPage({ viewport: { width: 874, height: 390 } }, async page => {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Emulation.setSafeAreaInsetsOverride', { insets: { left: 60, right: 60, top: 0, bottom: 21 } });
  await visit(page, '/docs/start-site');
  const sidebar = await page.getByTestId('sidebar-shown').boundingBox();
  const link = await page.getByTestId('nav-startHereSite').boundingBox();
  const heading = await page.locator('h1').boundingBox();
  expect([link.x >= 60, Math.round(sidebar.width), heading.x - (sidebar.x + sidebar.width) < 60]).toEqual([true, 266 + 60, true]);
  await page.getByTestId('sidebar-hide').click();
  await page.waitForFunction(() => document.querySelector('[data-testid="sidebar-rail"]')?.getBoundingClientRect().width >= 48 + 60);
  expect((await page.getByTestId('sidebar-show').boundingBox()).x >= 60).toBe(true);
}));

test('the sidebar can be shown after a full reload with it hidden', () => withPage({}, async page => {
  await visit(page, '/docs/start');
  await page.getByTestId('sidebar-hide').click();
  await page.waitForFunction(key => localStorage.getItem(key) === 'false', STATE_PREFIX + 'sidebar');
  await page.reload();
  await page.waitForSelector('html[data-boot-ms]');
  await page.getByTestId('sidebar-show').click();
  await page.waitForFunction(() => {
    const sidebar = document.querySelector('[data-testid="sidebar-shown"]');
    return sidebar && Number(getComputedStyle(sidebar).opacity) === 1 && sidebar.getBoundingClientRect().left === 0;
  });
  await page.getByTestId('nav-startHereSite').click();
  await page.getByTestId('h-routes-with-parameters').waitFor();
  expect(new URL(page.url()).pathname).toBe('/docs/start-site');
}));

test('hiding and showing the sidebar keeps rail icons on-screen, stays behind the frame, and moves the article monotonically', async () => {
  const sampleMotion = async (page, trigger, settled) => {
    const startMainX = await page.getByTestId('page').evaluate(el => el.getBoundingClientRect().left);
    await page.evaluate(() => {
      window.__motionSamples = [];
      window.__sampling = true;
      const read = () => {
        const sidebar = document.querySelector('[data-testid="sidebar-shown"]');
        const rail = document.querySelector('[data-testid="sidebar-rail"]');
        const frame = document.querySelector('[data-testid="page-frame"]');
        const main = document.querySelector('[data-testid="page"]');
        const railIcons = [...document.querySelectorAll('[data-testid="sidebar-show"] svg, [data-testid="search-rail"] svg')]
          .map(icon => icon.getBoundingClientRect().left);
        window.__motionSamples.push({
          railIconMinLeft: Math.min(...railIcons),
          sidebarRight: sidebar.getBoundingClientRect().right,
          sidebarOpacity: Number(getComputedStyle(sidebar).opacity),
          railOpacity: Number(getComputedStyle(rail).opacity),
          frameLeft: frame.getBoundingClientRect().left,
          mainLeft: main.getBoundingClientRect().left,
        });
        if (window.__sampling) requestAnimationFrame(read);
      };
      requestAnimationFrame(read);
    });
    await trigger();
    await page.waitForFunction(settled);
    await page.evaluate(() => new Promise(done => requestAnimationFrame(() => { window.__sampling = false; done(); })));
    const samples = await page.evaluate(() => window.__motionSamples);
    const endMainX = await page.getByTestId('page').evaluate(el => el.getBoundingClientRect().left);
    return { startMainX, endMainX, samples };
  };

  await withPage({}, async page => {
    await visit(page, '/docs/start');
    const close = await sampleMotion(
      page,
      () => page.getByTestId('sidebar-hide').click(),
      () => Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left) === 56
        && Number(getComputedStyle(document.querySelector('[data-testid="sidebar-rail"]')).opacity) === 1,
    );
    const open = await sampleMotion(
      page,
      () => page.getByTestId('sidebar-show').click(),
      () => Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left) === 266
        && Number(getComputedStyle(document.querySelector('[data-testid="sidebar-shown"]')).opacity) === 1,
    );
    for (const [direction, run] of [['close', close], ['open', open]]) {
      const [low, high] = [Math.min(run.startMainX, run.endMainX), Math.max(run.startMainX, run.endMainX)];
      for (const s of run.samples) {
        expect([direction, s.railIconMinLeft >= 0]).toEqual([direction, true]);
        expect([direction, s.sidebarRight <= s.frameLeft + 1]).toEqual([direction, true]);
        expect([direction, s.mainLeft >= low - 1 && s.mainLeft <= high + 1]).toEqual([direction, true]);
      }
    }
  });

  await withPage({ reducedMotion: 'reduce' }, async page => {
    await visit(page, '/docs/start');
    await page.getByTestId('sidebar-hide').click();
    await page.waitForFunction(() => Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left) === 56);
    await page.getByTestId('sidebar-show').click();
    await page.waitForFunction(() => Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left) === 266);
  });
});

test('toggling the sidebar keeps the page frame pinned when scrolled, avoids narrow-desktop overflow, and preserves pre-paint alignment', async () => {
  const sampleFrame = async (page, trigger, settled) => {
    await page.evaluate(() => {
      window.__frameSamples = [];
      window.__samplingFrame = true;
      const read = () => {
        const frame = document.querySelector('[data-testid="page-frame"]').getBoundingClientRect();
        const main = document.querySelector('[data-testid="page"]').getBoundingClientRect();
        const tocEl = document.querySelector('[data-testid="toc"]');
        const toc = tocEl && tocEl.getBoundingClientRect().width > 0 ? tocEl.getBoundingClientRect() : null;
        window.__frameSamples.push({
          top: Math.round(frame.top),
          right: Math.round(frame.right), edge: Math.round(document.documentElement.getBoundingClientRect().right),
          bottom: Math.round(frame.bottom),
          mainRight: Math.round(main.right),
          tocLeft: toc ? Math.round(toc.left) : null,
        });
        if (window.__samplingFrame) requestAnimationFrame(read);
      };
      requestAnimationFrame(read);
    });
    await trigger();
    await page.waitForFunction(settled);
    await page.evaluate(() => new Promise(done => requestAnimationFrame(() => { window.__samplingFrame = false; done(); })));
    return page.evaluate(() => window.__frameSamples);
  };

  for (const [label, viewport, scrollY] of [
    ['scrolled-1440', { width: 1440, height: 900 }, 1200],
    ['roomy-1280', { width: 1280, height: 900 }, 0],
    ['narrow-1000', { width: 1000, height: 900 }, 0],
  ]) {
    await withPage({ viewport }, async page => {
      await visit(page, '/docs/start-site');
      if (scrollY) await page.evaluate(y => window.scrollTo(0, y), scrollY);
      const close = await sampleFrame(
        page,
        () => page.getByTestId('sidebar-hide').click(),
        () => Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left) === 56,
      );
      const open = await sampleFrame(
        page,
        () => page.getByTestId('sidebar-show').click(),
        () => Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left) === 266,
      );
      for (const [direction, samples] of [['close', close], ['open', open]]) {
        for (const s of samples) {
          expect([label, direction, s.top, s.right, s.bottom]).toEqual([label, direction, 16, s.edge - 16, viewport.height - 16]);
          expect([label, direction, s.mainRight <= s.right]).toEqual([label, direction, true]);
          if (s.tocLeft !== null) expect([label, direction, s.mainRight <= s.tocLeft]).toEqual([label, direction, true]);
        }
      }
    });
  }

  await withPage({}, async page => {
    await visit(page, '/docs/start');
    await page.getByTestId('sidebar-hide').click();
    await page.waitForFunction(() => Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left) === 56);
    const release = Promise.withResolvers();
    await page.route(/\/assets\/site\.[^/]+\.js$/, async route => {
      await release.promise;
      await route.continue();
    });
    try {
      await page.goto(origin + '/docs/start', { waitUntil: 'commit' });
      await page.waitForSelector('[data-testid="page-frame"]');
      const prepaint = await page.evaluate(() => ({
        booted: document.documentElement.hasAttribute('data-boot-ms'),
        frameLeft: Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left),
        mainLeft: Math.round(document.querySelector('[data-testid="page"]').getBoundingClientRect().left),
      }));
      release.resolve();
      await page.waitForSelector('html[data-boot-ms]');
      const booted = await page.evaluate(() => ({
        frameLeft: Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left),
        mainLeft: Math.round(document.querySelector('[data-testid="page"]').getBoundingClientRect().left),
      }));
      expect(prepaint).toEqual({ booted: false, frameLeft: 56, mainLeft: booted.mainLeft });
      expect(booted.frameLeft).toBe(56);
    } finally {
      release.resolve();
    }
  });
});

test("a sidebar group's chevron sits at the right end of its row, after a one-line title too", () => withPage({}, async page => {
  await visit(page, '/docs/exact2/reference/contract-grammar');
  const rows = await page.locator('[data-testid^="nav-toggle-"]').evaluateAll(toggles => toggles.map(toggle => {
    const chevron = toggle.querySelector('svg, img');
    const padRight = parseFloat(getComputedStyle(toggle).paddingRight) + parseFloat(getComputedStyle(toggle).borderRightWidth);
    return [toggle.textContent.trim(), Math.round(toggle.getBoundingClientRect().right - chevron.getBoundingClientRect().right - padRight)];
  }));
  expect(rows.map(([title]) => title)).toContain('Exact developer reference');
  expect(rows).toEqual(rows.map(([title]) => [title, 0]));
}));

test("a sidebar group's row highlights end to end under the pointer, chevron included, in light and dark", async () => {
  for (const colorScheme of ['light', 'dark']) await withPage({ colorScheme }, async page => {
    await visit(page, '/docs/exact2/learn/contract-for-humans');
    const pixel = (x, y) => page.screenshot({ clip: { x, y, width: 1, height: 1 } });
    for (const route of ['exact2ContractForHumans', 'exact2ContractForAgents']) {
      const toggle = page.getByTestId(`nav-toggle-${route}`);
      await toggle.scrollIntoViewIfNeeded();
      const row = await toggle.boundingBox();
      const edges = () => Promise.all([
        pixel(row.x + 4, row.y + 3),
        pixel(row.x + row.width / 2, row.y + 3),
        pixel(row.x + row.width - 5, row.y + 3),
      ]);
      await page.mouse.move(0, 0);
      const [rest] = await edges();
      for (const x of [row.x + 24, row.x + row.width - 16]) {
        await page.mouse.move(x, row.y + row.height / 2);
        await page.waitForFunction(testId => {
          const el = document.querySelector(`[data-testid="${testId}"]`);
          return el && el.getAnimations().length === 0;
        }, `nav-toggle-${route}`);
        const [first, ...others] = await edges();
        expect([colorScheme, route, first.equals(rest)]).toEqual([colorScheme, route, false]);
        expect([colorScheme, route, others.map(other => other.equals(first))]).toEqual([colorScheme, route, [true, true]]);
      }
    }
  });
});

test("a sidebar group row opens its Overview link and both show focus rings from the keyboard", () => withPage({}, async page => {
  await visit(page, '/docs/exact2/learn/contract-for-humans');
  await page.getByTestId('nav-toggle-exact2ContractForAgents').focus();
  const ring = () => page.evaluate(() => {
    const focused = document.activeElement, style = getComputedStyle(focused);
    return [focused.dataset.testid, focused.matches(':focus-visible') && style.outlineStyle !== 'none' && parseFloat(style.outlineWidth) > 0];
  });
  const first = await ring();
  await page.keyboard.press('Enter');
  await page.getByTestId('nav-exact2ContractForAgents').waitFor({ state: 'visible' });
  await page.keyboard.press('Tab');
  const second = await ring();
  expect([first, second]).toEqual([['nav-toggle-exact2ContractForAgents', true], ['nav-exact2ContractForAgents', true]]);
  await page.keyboard.press('Enter');
  await page.waitForURL('**/docs/exact2/learn/contract-for-agents');
}));

test('the sidebar divider sits centered between the section tabs and the navigation list', async () => {
  const gaps = (page, prefix) => page.evaluate(prefix => {
    const lastTab = document.querySelector(`[data-testid="${prefix}tab-reference"]`);
    const tabs = lastTab.parentElement;
    const firstItem = document.querySelector(`[data-testid="${prefix}sidebar"] nav`).firstElementChild.firstElementChild.firstElementChild;
    const border = parseFloat(getComputedStyle(tabs).borderBottomWidth);
    const dividerTop = tabs.getBoundingClientRect().bottom - border;
    const dividerBottom = tabs.getBoundingClientRect().bottom;
    return [
      Math.round((dividerTop - lastTab.getBoundingClientRect().bottom) * 10) / 10,
      Math.round((firstItem.getBoundingClientRect().top - dividerBottom) * 10) / 10,
    ];
  }, prefix);

  await withPage({}, async page => {
    for (const path of ['/docs/reference/cli', '/docs/start']) {
      await visit(page, path);
      expect([path, await gaps(page, '')]).toEqual([path, [10, 10]]);
    }
  });

  await withPage({ viewport: { width: 390, height: 844 } }, async page => {
    await visit(page, '/docs/reference/cli');
    await page.getByTestId('menu').click();
    await page.getByTestId('site-menu').waitFor({ state: 'visible' });
    expect(await gaps(page, 'menu-')).toEqual([10, 10]);
  });
});

registerBottomDividerTests({ visit, withPage });
registerSidebarShadowTests({ visit, withPage });
registerScrollbarLayoutTests({ visit, pollUntil });

const widths = readFileSync(resolve(import.meta.dir, '../components/widths.contract'), 'utf8');
const [WIDE, ROOMY] = ['wideFrom', 'roomyFrom'].map(name => Number(new RegExp(`^fn ${name}\\(\\)\\s*(?::|->)\\s*number\\s*=\\s*(\\d+)$`, 'm').exec(widths)?.[1]));
for (const interactive of [false, true]) {
  for (const width of [WIDE - 1, WIDE, WIDE + 1, ROOMY - 1, ROOMY, ROOMY + 1]) {
    test(`navigation and page actions are visible at ${width}px ${interactive ? 'after activation' : 'before JavaScript'}`, () =>
      withPage({ viewport: { width, height: 900 }, javaScriptEnabled: interactive }, async page => {
        await visit(page, '/docs/start-site', interactive);
        const nav = page.getByTestId(width >= WIDE ? 'sidebar-shown' : 'menu');
        const actions = page.getByTestId(width >= ROOMY ? 'toc' : 'page-actions');
        for (const control of [nav, actions]) {
          const box = await control.boundingBox();
          expect(box?.width).toBeGreaterThan(30);
          expect(box?.height).toBeGreaterThan(20);
          if (interactive) expect(await control.evaluate(e => !!e.closest('[inert]'))).toBe(false);
        }
        if (interactive && width < WIDE) {
          await nav.click();
          await page.getByTestId('menu-nav-startHere').click();
          await page.waitForURL('**/docs/start');
          expect(new URL(page.url()).pathname).toBe('/docs/start');
        }
      }));
  }
}

test('copying delivers the agent prompt and the current article after navigation', () => withPage({}, async page => {
  await page.addInitScript(() => {
    window.clipboardWrites = [];
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: text => { window.clipboardWrites.push(text); return Promise.resolve(); } },
    });
  });
  await visit(page, '/docs/agents');
  await page.getByTestId('agent-prompt-copy').click();
  await page.waitForFunction(() => window.clipboardWrites.length === 1);
  const prompt = await page.evaluate(() => window.clipboardWrites[0]);
  expect(prompt).toContain('Exact');
  expect(prompt).toContain('https://exact.expo.dev/docs/start.md');
  expect(prompt).not.toContain('docs.exact.example');

  await page.getByTestId('actions').click();
  await page.getByTestId('copy-markdown').click();
  await page.waitForFunction(() => window.clipboardWrites.length === 2);
  expect(await page.evaluate(() => window.clipboardWrites[1])).toContain('# Agent resources');

  await page.getByTestId('nav-startHereSite').click();
  await page.waitForSelector('html[data-boot-ms]');
  await page.getByTestId('h-routes-with-parameters').waitFor();
  await page.getByTestId('actions').click();
  await page.getByTestId('copy-markdown').click();
  await page.waitForFunction(() => window.clipboardWrites.length === 1);
  const markdown = await page.evaluate(() => window.clipboardWrites[0]);
  expect(markdown).toContain('# Build a website');
  expect(markdown).toContain('## Routes with parameters');
  expect(markdown).not.toContain('# Agent resources');
}));

const headTags = page => page.evaluate(() => [...document.head.children].filter(tag => tag.localName !== 'style').map(tag => tag.outerHTML).sort());
const headBecomes = (page, expected) => pollUntil(() => headTags(page), found => Bun.deepEquals(found, expected), { bound: 5000 });

test('after a link opens another page, also from the 404 page, and after Back, every head tag but the style sheets is the one a direct load of that page has', () => withPage({}, async page => {
  const openSiteFrom = async path => {
    await visit(page, path);
    const direct = await headTags(page);
    await page.getByTestId('nav-startHereSite').click();
    await page.waitForURL('**/docs/start-site');
    return direct;
  };
  await visit(page, '/docs/start-site');
  const startSite = await headTags(page);
  const home = await openSiteFrom('/docs');
  expect(await headBecomes(page, startSite)).toEqual(startSite);
  await page.goBack();
  await page.waitForURL(url => new URL(url).pathname === '/docs');
  expect(await headBecomes(page, home)).toEqual(home);
  await openSiteFrom('/no-such-page');
  expect(await headBecomes(page, startSite)).toEqual(startSite);
}));

test('small labels have at least 4.5:1 contrast in light and dark (WCAG 1.4.3)', async () => {
  for (const colorScheme of ['light', 'dark']) await withPage({ colorScheme }, async page => {
    await visit(page, '/docs/start-site');
    const ratios = labels => page.evaluate(labels => {
      const channel = value => (value /= 255) <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
      const luminance = css => { const [r, g, b] = css.match(/[\d.]+/g).map(Number); return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b); };
      const backdrop = node => {
        for (let element = node; element; element = element.parentElement) {
          const color = getComputedStyle(element).backgroundColor;
          if (color !== 'transparent' && !/^rgba\(.*,\s*0\)$/.test(color)) return color;
        }
        return 'rgb(255, 255, 255)';
      };
      const contrast = node => {
        const [high, low] = [luminance(getComputedStyle(node).color), luminance(backdrop(node))].sort((a, b) => b - a);
        return Math.round(((high + 0.05) / (low + 0.05)) * 100) / 100;
      };
      const leaf = (scope, text) => [...document.querySelectorAll(`${scope} *`)].find(node => !node.childElementCount && node.textContent.trim() === text);
      return labels.map(([scope, text]) => [text, leaf(scope, text) ? contrast(leaf(scope, text)) : 'missing']);
    }, labels);
    const onPage = await ratios([['body', 'Previous'], ['body', 'Next'], ['body', 'Is this helpful?'], ['body', 'On this page'], ['[data-testid="search-open"]', '⌘'], ['[data-testid="search-open"]', 'K'], ['[data-testid="sidebar-shown"]', 'Get started']]);
    await page.getByTestId('search-open').click();
    await page.locator('#search-hits a.exact-search-hit').first().waitFor();
    const inDialog = await ratios(['Get started', 'Navigate', 'Open', 'Close', 'Search by'].map(text => ['dialog', text]));
    expect([colorScheme, [...onPage, ...inDialog].filter(([, ratio]) => !(ratio >= 4.5))]).toEqual([colorScheme, []]);
  });
});

test('the theme buttons are at least 24 by 24 px before the footer scrolls into view (WCAG 2.5.8)', () => withPage({}, async page => {
  await visit(page, '/docs/start-site');
  const small = await page.locator('[data-testid^="theme-"]').evaluateAll(buttons => buttons
    .map(button => [button.dataset.testid, button.getBoundingClientRect()])
    .filter(([, box]) => box.width < 24 || box.height < 24)
    .map(([id, box]) => `${id} ${box.width}x${box.height}`));
  expect(small).toEqual([]);
}));

test('the release theme agrees with the scheme before and after boot', () => withPage({ colorScheme: 'light' }, async page => {
  const key = STATE_PREFIX + 'theme';
  const legacy = ['exact.state.theme', 'exact.state.#scheme'];
  await page.goto(origin + '/llms.txt');
  await page.evaluate(keys => keys.forEach(k => localStorage.setItem(k, '"dark"')), legacy);

  async function check(choice, scheme) {
    await page.route('**/*.js', route => route.abort());
    await visit(page, '/docs/start', false);
    expect(await page.evaluate(() => document.documentElement.hasAttribute('data-boot-ms'))).toBe(false);
    expect(await page.evaluate(() => getComputedStyle(document.documentElement).colorScheme)).toBe(scheme);
    await page.unroute('**/*.js');

    await visit(page, '/docs/start');
    expect(await page.getByTestId(`theme-${choice}`).getAttribute('aria-checked')).toBe('true');
    expect(await page.evaluate(() => getComputedStyle(document.documentElement).colorScheme)).toBe(scheme);
  }

  await check('system', 'light dark');
  await page.getByTestId('theme-dark').click();
  await page.waitForFunction(k => localStorage.getItem(k) === 'dark', key);
  await check('dark', 'dark');
  await page.getByTestId('theme-system').click();
  await page.waitForFunction(k => localStorage.getItem(k) === 'system', key);
  await check('system', 'light dark');
  expect(await page.evaluate(keys => keys.map(k => localStorage.getItem(k)), legacy)).toEqual(['"dark"', '"dark"']);
}));

test('a late Copy markdown answer copies nothing after a later copy', () => withPage({}, async page => {
  await page.addInitScript(() => {
    window.clipboardWrites = [];
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: text => { window.clipboardWrites.push(text); return Promise.resolve(); } },
    });
  });
  let held = Promise.withResolvers();
  await page.route('**/docs/agents.md', route => held.resolve(route));
  const askMarkdown = async () => {
    held = Promise.withResolvers();
    await page.getByTestId('actions').click();
    await page.getByTestId('copy-markdown').click();
    await page.keyboard.press('Escape');
    return held.promise;
  };
  const release = async route => {
    const answered = page.waitForResponse(response => response.request() === route.request());
    await route.continue();
    await (await answered).finished();
    await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
  };
  await visit(page, '/docs/agents');

  const beforeCopy = await askMarkdown();
  await page.getByTestId('agent-prompt-copy').click();
  await page.waitForFunction(() => window.clipboardWrites.length === 1);
  await release(beforeCopy);
  expect(await page.evaluate(() => window.clipboardWrites.length)).toBe(1);
  expect(await page.getByTestId('copy-markdown').textContent()).toBe('Copy markdown');
}));

for (const kind of ['table of contents', 'permalink']) {
  test(`${kind} URLs retain their article without JavaScript`, () => withPage({ javaScriptEnabled: false }, async page => {
    await visit(page, '/docs/start-site', false);
    const link = kind === 'table of contents'
      ? page.getByTestId('toc').locator('a').filter({ hasText: 'Routes with parameters' })
      : page.getByTestId('h-routes-with-parameters').locator('..').getByRole('link', { name: 'Link to this section' });
    const href = await link.evaluate(a => a.href);
    expect(new URL(href).pathname).toBe('/docs/start-site');
    const opened = await page.context().newPage();
    await opened.goto(href);
    await headingInView(opened);
    expect(new URL(opened.url()).hash).toBe('#routes-with-parameters');
  }));
}

for (const width of [800, 1440]) {
  test(`the search shortcut works with the sidebar hidden at ${width}px`, () => withPage({ viewport: { width, height: 900 } }, async page => {
    await visit(page, '/docs/start');
    if (width === 1440) await page.getByTestId('sidebar-hide').click();
    await page.keyboard.press('ControlOrMeta+k');
    await page.getByTestId('search-input').waitFor({ state: 'visible' });
    expect(await page.getByTestId('search-input').evaluate(e => e === document.activeElement)).toBe(true);
  }));
}

test('published Markdown feedback follows the app policy', async () => {
  const latest = await fetch(origin + '/docs/start.md');
  expect(latest.headers.get('content-type')).toContain('text/markdown');
  const latestInstructions = (await latest.text()).match(/<AgentInstructions>([\s\S]*?)<\/AgentInstructions>/)?.[1] ?? '';
  expect(latestInstructions).toContain('exact feedback status');
  expect(latestInstructions).toContain('exact feedback note --kind rough');
  expect(latestInstructions).toContain('never');
  expect(latestInstructions).not.toContain('bun exact.mjs');
  expect(latestInstructions).not.toContain('npx');
  expect(latestInstructions).not.toContain('curl');

  const archived = await fetch(origin + '/docs/exact2/start.md');
  expect(archived.headers.get('content-type')).toContain('text/markdown');
  const archivedInstructions = (await archived.text()).match(/<AgentInstructions>([\s\S]*?)<\/AgentInstructions>/)?.[1] ?? '';
  expect(archivedInstructions).toContain('bun exact.mjs feedback status');
  expect(archivedInstructions).toContain('bun exact.mjs feedback note');
  expect(archivedInstructions).toContain('never');
  expect(archivedInstructions).toContain('EXACT_FEEDBACK=0');
});

function readSetupPrompt() {
  const markdown = readFileSync(resolve(import.meta.dir, '../pages/home.md'), 'utf8');
  return markdown.match(/^```prompt [^\n]*\n([\s\S]*?)\n```$/m)[1];
}

test('the home page copies the start prompt, and the whole setup prompt from its collapsed frame', () => withPage({}, async page => {
  await page.addInitScript(() => {
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: text => { window.copiedText = text; return Promise.resolve(); } },
    });
  });
  await visit(page, '/docs');
  await page.getByTestId('agent-pill').click();
  await page.waitForFunction(() => typeof window.copiedText === 'string');
  const guide = await page.evaluate(() => window.copiedText);
  expect(guide).toContain('https://exact.expo.dev/docs/start.md');

  const setup = page.getByTestId('setup');
  const setupPrompt = readSetupPrompt();
  expect(await setup.getByTestId('setup-prompt').isVisible()).toBe(true);
  expect(await setup.getByTestId('setup-prompt').textContent()).toBe(setupPrompt.split('\n\n').slice(0, 3).join('\n\n'));
  expect(await setup.getByTestId('setup-prompt-full').isVisible()).toBe(false);
  await setup.getByTestId('copy').click();
  await page.waitForFunction(previous => window.copiedText !== previous, guide);
  expect(await page.evaluate(() => window.copiedText)).toBe(setupPrompt);
}));

registerAgentPillTests({ visit, withPage });
registerArticleLayoutTests({ visit, withPage });

test("without JavaScript the setup prompt links to the home page's Markdown, which holds all of it", () => withPage({ javaScriptEnabled: false }, async page => {
  await visit(page, '/docs', false);
  const opened = page.context().waitForEvent('page');
  await page.getByTestId('setup').getByRole('link', { name: 'View markdown' }).click();
  const markdown = await opened;
  await markdown.waitForURL(origin + '/docs.md');
  expect(await markdown.locator('body').innerText()).toContain(readSetupPrompt());
}));

test('the prompt follows every introductory paragraph', () => withPage({}, async page => {
  await visit(page, '/docs/exact2/recipes/porting-and-release');
  const last = page.getByText('What ships.', { exact: true });
  await last.waitFor();
  expect(await last.evaluate(e => !!(e.compareDocumentPosition(document.querySelector('[data-testid="agent-prompt-copy"]')) & Node.DOCUMENT_POSITION_FOLLOWING))).toBe(true);
}));

for (const path of ['/docs/start?from=https%3A%2F%2Fevil.example%2Flogin', '/docs/start-site?from=%2Fstart-here']) {
  test(`the redirect banner rejects an unrelated source on ${path}`, () => withPage({}, async page => {
    await visit(page, path);
    await page.getByRole('heading', { level: 1, name: path.startsWith('/docs/start?') ? 'Run your first Exact app' : 'Build a website', exact: true }).waitFor();
    expect(await page.getByTestId('redirected').isVisible()).toBe(false);
  }));
}

registerDocsRouteTests({ visit, withPage, visitWithTools, headingInView, headTags, headBecomes, getOrigin: () => origin });

test('Open in AI uses the public page or its repository source', () => withPage({}, async page => {
  await visit(page, '/docs/start-site');
  await page.getByTestId('actions').click();
  const href = await page.getByTestId('open-chatgpt').getAttribute('href');
  const prompt = new URL(href).searchParams.get('q');
  if (site.origin) expect(prompt).toContain(site.origin + '/docs/start-site.md');
  else expect(prompt).toContain('web/AUTHORING.md');
  expect(prompt).not.toContain('docs.exact.example');
}));

async function visitWithTools(page, path = '/docs/start', open = visit) {
  await page.addInitScript(() => {
    window.offered = [];
    Object.defineProperty(Document.prototype, 'modelContext', {
      configurable: true,
      value: { registerTool: (tool, { signal }) => {
        window.offered.push(tool);
        signal.addEventListener('abort', () => { window.offered = window.offered.filter(other => other !== tool); });
        return Promise.resolve();
      } },
    });
  });
  await open(page, path);
  await page.waitForFunction(() => window.offered.length === 6);
  return (name, input) => page.evaluate(([name, input]) => window.offered.find(tool => tool.name === name).execute(input), [name, input]);
}

const searchHit = { objectID: '1', url: 'https://exact.expo.dev/docs/start-site#routes-with-parameters', hierarchy: { lvl0: 'Get started', lvl1: 'Build a website', lvl2: 'Routes with parameters' } };
const searchHeaders = { 'access-control-allow-origin': '*', 'access-control-allow-headers': '*' };
const searchAnswer = JSON.stringify([{ title: 'Get started > Build a website > Routes with parameters', path: '/docs/start-site#routes-with-parameters' }]);

test('search groups hits by section, each page with its description or matching snippet', () => withPage({}, async page => {
  const hit = (objectID, path, hierarchy, more) => ({ objectID, url: `https://exact.expo.dev${path}`, hierarchy, ...more });
  const game = { lvl0: 'Learn', lvl1: 'Write a game' };
  await page.route('https://*.algolia.net/**', route => route.fulfill({ headers: searchHeaders, json: { hits: [
    hit('1', '/docs/learn/games#the-loop', { ...game, lvl2: 'The loop' }, { description: 'Create a Rust game and simulate it one tick at a time.' }),
    hit('2', '/docs/learn/contract-for-humans', { lvl0: 'Learn', lvl1: 'Your first Contract component' }, {
      description: 'Connect a button to local state.', _snippetResult: { content: { value: 'a \u0001game\u0002 loop' } } }),
    hit('3', '/docs/reference/cli', { lvl0: 'Reference', lvl1: 'exact: command reference' }, { _snippetResult: { content: { value: 'run exact &lt;verb&gt; --game' } } }),
    hit('4', '/docs/learn/games', game, { description: 'Create a Rust game and simulate it one tick at a time.' }),
  ] } }));
  await visit(page, '/docs/reference/cli');
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByTestId('search-input').fill('game');
  await page.getByTestId('search-hit-3-page').waitFor();
  expect(await page.getByTestId('search-hit-1-page').getAttribute('href')).toBe('/docs/learn/games');
  expect(await page.getByTestId('search-hit-1-page').innerText()).toContain('Create a Rust game and simulate it one tick at a time.');
  expect(await page.getByTestId('search-hit-1').getAttribute('href')).toBe('/docs/learn/games#the-loop');
  expect(await page.getByTestId('search-hit-3-page').innerText()).toContain('run exact <verb> --game');
}));

test('Enter on a search hit, and a click on one, open its page and leave Search closed', () => withPage({}, async page => {
  await visit(page, '/docs/start-site');
  const searchOpen = () => page.evaluate(() => document.getElementById('search').open);
  await page.getByTestId('search-open').focus();
  await page.keyboard.press('Enter');
  await page.locator('#search-hits [aria-selected="true"]').waitFor();
  const chosen = await page.locator('#search-hits [aria-selected="true"]').getAttribute('href');
  await page.keyboard.press('Enter');
  await page.waitForURL(`**${chosen}`);
  await page.waitForSelector('html[data-boot-ms]');
  expect(await searchOpen()).toBe(false);
  await page.getByTestId('search-open').click();
  const other = page.locator(`#search-hits [role="option"]:not([href="${chosen}"])`).first();
  const clicked = await other.getAttribute('href');
  await other.click();
  await page.waitForURL(`**${clicked}`);
  await page.waitForSelector('html[data-boot-ms]');
  expect(await searchOpen()).toBe(false);
}));

test("a page offers its tools to a browser's agent, and each tool answers a call", () => withPage({}, async page => {
  await page.route('https://*.algolia.net/**', route => route.fulfill({ json: { hits: [searchHit] }, headers: searchHeaders }));
  const call = await visitWithTools(page);
  expect(await page.evaluate(() => window.offered.map(tool => [tool.name, tool.annotations.readOnlyHint]))).toEqual([
    ['search_docs', true], ['get_page_markdown', true], ['get_page_info', true], ['get_site_overview', true], ['list_sections', true], ['navigate_page', false]]);

  expect(await call('search_docs', { query: 'routes with parameters', limit: 3 })).toMatchObject({
    outcome: 'ok', value: searchAnswer });
  expect((await call('get_page_markdown', { path: '', section: '' })).value).toStartWith('# Run your first Exact app');
  expect((await call('get_page_markdown', { path: `${site.origin || origin}/docs/start-site.md`, section: 'routes with parameters' })).value).toStartWith('# Build a website\n## Routes with parameters');
  expect(JSON.parse((await call('get_page_info', { path: '/docs/start-site/' })).value)).toMatchObject({
    path: '/docs/start-site', title: 'Build a website', modificationDate: expect.stringMatching(/^\d{4}-\d{2}-\d{2}$/),
    headings: expect.arrayContaining([{ level: 2, text: 'Routes with parameters' }]) });
  expect((await call('get_site_overview', {})).value).toBe(readFileSync(resolve(dist, 'llms.txt'), 'utf8'));
  expect(JSON.parse((await call('list_sections', { area: '', section: '' })).value).map(area => area.area)).toEqual(['home', 'learn', 'reference']);
  expect(JSON.parse((await call('list_sections', { area: 'home', section: 'Get started' })).value)[0]).toEqual({
    section: 'Get started', title: 'Run your first Exact app', path: '/docs/start' });
  expect(await call('get_page_markdown', { path: '/no-such-page', section: '' })).toMatchObject({ outcome: 'failed', message: expect.stringContaining('No page is at /no-such-page') });

  expect(await call('navigate_page', { path: '/docs/start-site' })).toMatchObject({ outcome: 'ok', value: 'Opened /docs/start-site.' });
  await page.waitForURL('**/docs/start-site');
  await page.waitForSelector('html[data-boot-ms]');
  await page.waitForFunction(() => window.offered.length === 6);
  expect(await call('navigate_page', { path: '/no-such-page' })).toMatchObject({ outcome: 'failed' });
  expect(new URL(page.url()).pathname).toBe('/docs/start-site');
}));

test('a WebMCP search retries the same request after a transient failure', () => withPage({}, async page => {
  const requests = [];
  await page.route('https://*.algolia.net/**', route => {
    requests.push(route.request().postDataJSON());
    return route.fulfill({
      status: requests.length === 1 ? 503 : 200,
      json: { hits: [searchHit] },
      headers: searchHeaders,
    });
  });
  const call = await visitWithTools(page);
  const input = { query: ' routes with parameters ', limit: 3 };
  expect(await call('search_docs', input)).toMatchObject({ outcome: 'failed', message: 'Search answered 503.' });
  expect(await call('search_docs', input)).toMatchObject({ outcome: 'ok', value: searchAnswer });
  expect(requests).toEqual(Array(2).fill({
    query: 'routes with parameters', hitsPerPage: 3, removeWordsIfNoResults: 'lastWords', removeStopWords: ['en'], queryLanguages: ['en'],
    analyticsTags: ['search_docs'],
  }));
}));

test('a table-of-contents link scrolls to its heading while a WebMCP search waits for its answer', () => withPage({}, async page => {
  let asked;
  const searching = new Promise(resolve => { asked = resolve; });
  await page.route('https://*.algolia.net/**', () => asked());
  const call = await visitWithTools(page, '/docs/start-site');
  call('search_docs', { query: 'routes', limit: 3 }).catch(() => {});
  await searching;
  await page.locator('[data-testid="toc"] a[href="/docs/start-site#routes-with-parameters"]').click();
  await headingInView(page);
  expect(new URL(page.url()).hash).toBe('#routes-with-parameters');
}));

test('WebMCP search and section tools explain invalid inputs', () => withPage({}, async page => {
  const call = await visitWithTools(page);
  expect(await call('search_docs', { query: ' ', limit: 3 })).toMatchObject({ outcome: 'failed', message: 'query must not be empty.' });
  expect(await call('search_docs', { query: 'tabs', limit: 21 })).toMatchObject({ outcome: 'failed', message: 'limit must be a whole number from 1 to 20.' });
  expect(await call('list_sections', { area: 'unknown', section: '' })).toMatchObject({ outcome: 'failed', message: expect.stringContaining('No area is "unknown".') });
  expect(await call('list_sections', { area: 'home', section: 'unknown' })).toMatchObject({ outcome: 'failed', message: expect.stringContaining('No section of home is "unknown".') });
}));

test('WebMCP reads headings after an inline code span that starts with three backticks', () => withPage({}, async page => {
  const path = '/docs/exact2/reference/developer/generate-typescript-data-source-types';
  const call = await visitWithTools(page, path);
  const info = await call('get_page_info', { path });
  const section = await call('get_page_markdown', { path, section: 'What a data module can use' });
  expect(JSON.parse(info.value).headings).toContainEqual({ level: 2, text: 'What a data module can use' });
  expect(section).toMatchObject({ outcome: 'ok', value: expect.stringContaining('\n## What a data module can use\n') });
  await page.getByRole('heading', { level: 2, name: 'What a data module can use', exact: true }).waitFor();
  expect(await page.getByTestId('toc').getByRole('link', { name: 'What a data module can use', exact: true }).getAttribute('href')).toBe(`${path}#what-a-data-module-can-use`);
}));

test('WebMCP page info uses metadata and headings from one build', () => withPage({}, async page => {
  await page.route('**/assets/markdown/**/*.md', route => route.fulfill({ body: '# A newer guide\n\n## A newer heading\n' }));
  await page.addInitScript(() => {
    const parse = Date.parse;
    Date.parse = value => String(value).endsWith(' UTC') ? NaN : parse(value);
  });
  const call = await visitWithTools(page);
  const pages = JSON.parse(readFileSync(resolve(import.meta.dir, '../content/pages.json'), 'utf8'));
  const { title, description, updated } = pages.find(page => page.route === 'startHereSite');
  const result = await call('get_page_info', { path: '/docs/start-site' });
  expect(result.outcome).toBe('ok');
  expect(JSON.parse(result.value)).toMatchObject({
    title, description, modificationDate: updated,
    headings: expect.arrayContaining([{ level: 2, text: 'Routes with parameters' }]),
  });
}));

test('WebMCP rereads section offsets when a deployment replaces the Markdown', () => withPage({}, async page => {
  const body = '# A newer guide\n\nAn introduction in the new build.\n\n## A setting\n\nNew text.\n\n## Routes with parameters\n\nA separate section.\n';
  const digest = createHash('sha256').update(body).digest('hex');
  let metadataReads = 0;
  const requests = [];
  page.on('request', request => {
    const path = new URL(request.url()).pathname;
    if (path.startsWith('/assets/markdown/')) requests.push(path);
  });
  await page.route('**/assets/markdown/tools/startHereSite.json', route => {
    if (++metadataReads === 1) return route.continue();
    return route.fulfill({ json: { digest, headings: markdownHeadings(body) } });
  });
  await page.route('**/assets/markdown/startHereSite.md', route => route.fulfill({ body }));
  const call = await visitWithTools(page);
  expect(await call('get_page_markdown', { path: '/docs/start-site', section: 'A setting' })).toMatchObject({
    outcome: 'ok', value: '# A newer guide\n## A setting\n\nNew text.',
  });
  expect(requests).toEqual([
    '/assets/markdown/tools/startHereSite.json', '/assets/markdown/startHereSite.md',
    '/assets/markdown/tools/startHereSite.json', '/assets/markdown/startHereSite.md',
  ]);
}));

test('WebMCP navigation is marked non-read-only', () => withPage({}, async page => {
  await visitWithTools(page);
  expect(await page.evaluate(() => window.offered.find(tool => tool.name === 'navigate_page').annotations)).toMatchObject({
    readOnlyHint: false,
  });
}));

test('WebMCP navigation resolves paths against the published pages', () => withPage({}, async page => {
  const call = await visitWithTools(page);
  const cases = [
    ['/docs/start-site/#routes-with-parameters', 'ok', 'Opened /docs/start-site.', '/docs/start-site#routes-with-parameters'],
    ['', 'ok', 'Opened /docs/start-site.', '/docs/start-site#routes-with-parameters'],
    ['/start-here', 'ok', 'Opened /docs/start.', '/docs/start'],
    ['/dev-components', 'failed', expect.stringContaining('No page is at /dev-components.'), '/docs/start'],
    ['#routes-with-parameters', 'failed', expect.stringContaining('path must start with'), '/docs/start'],
    [`${site.origin || origin}/docs/start-site.md#routes-with-parameters`, 'ok', 'Opened /docs/start-site.', '/docs/start-site#routes-with-parameters'],
  ];
  for (const [path, outcome, expected, location] of cases) {
    const res = await call('navigate_page', { path });
    expect(res).toMatchObject(outcome === 'ok' ? { outcome, value: expected } : { outcome, message: expected });
    await page.waitForURL(origin + location);
    await page.waitForSelector('html[data-boot-ms]');
    await page.waitForFunction(() => window.offered.length === 6);
  }
  await headingInView(page);
}));

test('WebMCP accepts uppercase URL schemes on the docs origin', () => withPage({}, async page => {
  const call = await visitWithTools(page);
  const path = `${site.origin || origin}/docs/start`.replace(/^https?:/, scheme => scheme.toUpperCase());
  expect(await call('get_page_info', { path })).toMatchObject({ outcome: 'ok' });
  expect(await call('get_page_markdown', { path, section: '' })).toMatchObject({ outcome: 'ok' });
  expect(await call('navigate_page', { path })).toMatchObject({ outcome: 'ok' });
  expect(await call('navigate_page', { path: 'HTTPS://example.invalid/docs/start' })).toMatchObject({
    outcome: 'failed', message: expect.stringContaining('path must start with'),
  });
}));

test('WebMCP same-visit navigation keeps the helpful vote and active heading', () => withPage({}, async page => {
  const call = await visitWithTools(page, '/docs/start-site');
  await page.getByTestId('helpful-yes').click();
  const active = page.getByTestId('toc-active');
  const heading = await active.getAttribute('href');
  expect(await call('navigate_page', { path: '' })).toMatchObject({ outcome: 'ok', value: 'Opened /docs/start-site.' });
  expect(await page.evaluate(() => ({
    vote: document.querySelector('[data-testid="helpful-thanks"]')?.textContent,
    heading: document.querySelector('[data-testid="toc-active"]')?.getAttribute('href'),
  }))).toEqual({ vote: 'Thanks for the feedback.', heading });

  expect(await call('navigate_page', { path: '/docs/start-site#routes-with-parameters' })).toMatchObject({ outcome: 'ok' });
  await headingInView(page);
  expect(await page.getByTestId('helpful-thanks').textContent()).toBe('Thanks for the feedback.');
}));

test('WebMCP navigation stays unavailable when the search dialog closes and opens again in one turn', () => withPage({}, async page => {
  await visitWithTools(page);
  const navigate = await page.evaluateHandle(() => window.offered.find(tool => tool.name === 'navigate_page').execute);
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByTestId('search-input').waitFor({ state: 'visible' });
  expect(await page.evaluate(async () => {
    const dialog = document.getElementById('search');
    const closed = new Promise(done => dialog.addEventListener('close', done, { once: true }));
    dialog.close();
    document.querySelector('[data-testid="search-open"]').click();
    await closed;
    await new Promise(requestAnimationFrame);
    return dialog.open;
  })).toBe(true);
  expect(await navigate.evaluate(execute => execute({ path: '/docs/start-site' }))).toMatchObject({ outcome: 'failed' });
  expect(new URL(page.url()).pathname).toBe('/docs/start');
}));

test('WebMCP navigation is unavailable while the search dialog is modal', () => withPage({}, async page => {
  const call = await visitWithTools(page);
  const navigate = await page.evaluateHandle(() => window.offered.find(tool => tool.name === 'navigate_page').execute);
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByTestId('search-input').waitFor({ state: 'visible' });
  const result = await navigate.evaluate(execute => execute({ path: '/docs/start-site' }));
  expect(result).toMatchObject({ outcome: 'failed' });
  expect(await page.evaluate(() => window.offered.some(tool => tool.name === 'navigate_page'))).toBe(false);
  expect(new URL(page.url()).pathname).toBe('/docs/start');

  await page.keyboard.press('Escape');
  await page.waitForFunction(() => window.offered.some(tool => tool.name === 'navigate_page'));
  expect(await call('navigate_page', { path: '/docs/start-site' })).toMatchObject({ outcome: 'ok' });
  await page.waitForURL('**/docs/start-site');
  await page.getByTestId('h-routes-with-parameters').waitFor();
}));

for (const mode of ['default', '--loopback', '--lan']) {
  test(`start serves the published site on the requested port (${mode})`, async () => {
    mkdirSync(resolve(import.meta.dir, '../../../target'), { recursive: true }); const fixture = mkdtempSync(resolve(import.meta.dir, '../../../target/docs-start-'));
    let child;
    try {
      cpSync(resolve(import.meta.dir, '..'), fixture, { recursive: true, preserveTimestamps: true, filter: path => !path.split('/').some(part => ['node_modules', 'target', '.exact', 'dist.pages'].includes(part)) });
      const reservation = createServer();
      await new Promise(resolve => reservation.listen(0, '0.0.0.0', resolve));
      const port = reservation.address().port;
      await new Promise(resolve => reservation.close(resolve));
      const command = JSON.parse(readFileSync(resolve(fixture, 'package.json'), 'utf8')).scripts.start.split(' ');
      expect(command.shift()).toBe('bun');
      command.push('--port', String(port), ...(mode === 'default' ? [] : [mode]));
      child = spawn(process.execPath, command, { cwd: fixture, env: { ...process.env, PORT: '0' }, stdio: ['ignore', 'pipe', 'pipe'] });
      let output = '';
      const url = await new Promise((resolve, reject) => {
        const limit = setTimeout(() => reject(new Error(`start did not listen: ${output}`)), 30000);
        child.on('exit', code => { clearTimeout(limit); reject(new Error(`start exited ${code}: ${output}`)); });
        child.stderr.on('data', data => { output += data; });
        child.stdout.on('data', data => {
          output += data;
          const match = output.match(/http:\/\/127\.0\.0\.1:\d+/);
          if (match) { clearTimeout(limit); resolve(match[0]); }
        });
      });
      expect((await fetch(url + '/', { headers: { Accept: 'text/html' } })).status).toBe(200);
      const index = await fetch(url + '/llms.txt');
      expect(index.status).toBe(200);
      expect(await index.text()).toContain('# Exact Docs');
      expect((await fetch(url + '/docs/start.md')).headers.get('content-type')).toContain('text/markdown');
      const interfaces = Object.values(networkInterfaces()).flatMap(rows => rows ?? []);
      const lan = interfaces.find(({ family, internal }) => family === 'IPv4' && !internal);
      if (!lan) throw new Error('the LAN binding check needs a non-loopback IPv4 interface');
      const response = await fetch(`http://${lan.address}:${new URL(url).port}/llms.txt`, { signal: AbortSignal.timeout(2000) }).catch(() => null);
      if (mode === '--lan') expect(response?.status).toBe(200);
      else expect(response).toBeNull();
      expect(new URL(url).port).toBe(String(port));
    } finally {
      if (child && child.exitCode === null) {
        const exited = new Promise(resolve => child.once('exit', resolve));
        child.kill('SIGTERM');
        await exited;
      }
      rmSync(fixture, { recursive: true, force: true });
    }
  }, 120000);
}

for (const [from, label, path, title] of [
  ['/docs/exact2/recipes/permissions', 'error alert', '/docs/exact2/recipes/error-alert', 'Recipe: tell the person something failed'],
  ['/docs/exact2/recipes/app-json', 'Release', '/docs/exact2/recipes/porting-and-release', 'Recipe: porting an app, a release build, splitting the work'],
]) {
  test(`the short recipe label ${label} opens its titled page`, () => withPage({}, async page => {
    await visit(page, from);
    await page.getByRole('link', { name: label, exact: true }).click();
    await page.getByRole('heading', { name: title, level: 1, exact: true }).waitFor();
    expect(new URL(page.url()).pathname).toBe(path);
  }));
}

registerLandingArtTests({ visit, withPage });

test('landing page links and copy control have no underline at rest or hover and show a keyboard focus ring', () => withPage({ reducedMotion: 'reduce' }, async page => {
  await visit(page, '/');
  const links = await page.locator('#landing-header a[href], #landing-actions a[href], #landing-actions button').all();
  expect(links.length).toBeGreaterThan(0);
  for (const link of links) {
    const label = await link.innerText();
    const read = () => link.evaluate(async a => {
      await Promise.all(a.getAnimations().map(animation => animation.finished));
      const style = getComputedStyle(a);
      return {
        decoration: style.textDecorationLine,
        focusVisible: a.matches(':focus-visible'),
        outline: style.outlineStyle === 'none' ? null : [style.outline, style.outlineOffset],
      };
    });
    const rest = await read();
    expect(rest, label).toMatchObject({ decoration: 'none', outline: null });
    await link.hover();
    expect(await read(), label).toEqual(rest);
    await page.mouse.move(0, 0);
    await link.press('Tab');
    await page.keyboard.press('Shift+Tab');
    expect(await read(), label).toEqual({
      ...rest, focusVisible: true, outline: ['2px solid rgb(120, 131, 144)', '4px'],
    });
  }
}));

for (const path of ['/docs', '/docs/start-site', '/dev-components']) {
  test(`no chrome link on ${path} takes the accent colour or an underline on hover`, () => withPage({}, async page => {
    await visit(page, path);
    const devtools = await page.context().newCDPSession(page);
    const { root } = await devtools.send('DOM.getDocument');
    await devtools.send('CSS.enable');
    const { nodeIds } = await devtools.send('DOM.querySelectorAll', { nodeId: root.nodeId, selector: '#exact-root a[data-exact-control][href]' });
    expect(nodeIds.length).toBeGreaterThan(0);
    for (const nodeId of nodeIds) await devtools.send('CSS.forcePseudoState', { nodeId, forcedPseudoClasses: ['hover', 'focus-visible'] });
    const textLinks = await page.evaluate(() => {
      const accent = document.createElement('span');
      accent.style.color = 'var(--exact-accent, AccentColor)';
      document.getElementById('exact-root').append(accent);
      const drawnAsTextLink = a => getComputedStyle(a).color === getComputedStyle(accent).color || getComputedStyle(a).textDecorationLine.includes('underline');
      const links = [...document.querySelectorAll('#exact-root a[data-exact-control][href]')].filter(a => drawnAsTextLink(a));
      accent.remove();
      return links.map(a => a.getAttribute('href'));
    });
    expect(textLinks).toEqual([]);
  }));
}

const PRODUCTION = 'https://exact.expo.dev';
const FETCH_ATTEMPTS = 5;

async function withProduction(page) {
  const seen = { events: [], elsewhere: [] };
  page.on('request', request => {
    const { origin: from } = new URL(request.url());
    if (from !== PRODUCTION && from !== origin && !request.url().startsWith('data:')) seen.elsewhere.push(request.url());
  });
  await page.route(`${PRODUCTION}/**`, async route => {
    const { pathname, search } = new URL(route.request().url());
    for (let attempt = 1; attempt <= FETCH_ATTEMPTS; attempt++) {
      try {
        return await route.fulfill({ response: await route.fetch({ url: origin + pathname + search }) });
      } catch {
        await new Promise(resolve => setTimeout(resolve, 20 * attempt));
      }
    }
    await route.abort().catch(() => {});
  });
  await page.route(`${PRODUCTION}/_event`, route => {
    seen.events.push(JSON.parse(route.request().postData()));
    return route.fulfill({ status: 204 });
  });
  return seen;
}

async function visitProduction(page, path) {
  await page.goto(PRODUCTION + path);
  await page.waitForSelector('html[data-boot-ms]');
}

const named = (seen, name) => seen.events.filter(e => e.name === name).map(e => e.params);

async function until(check) {
  for (const end = Date.now() + 10000; !check();) {
    if (Date.now() > end) throw new Error(`timed out: ${check}`);
    await new Promise(done => setTimeout(done, 25));
  }
}

test('analytics posts page views, home page clicks and section views, and page votes to exact.expo.dev itself', () => withPage({}, async page => {
  const seen = await withProduction(page);
  await visitProduction(page, '/docs');
  await until(() => named(seen, 'page_view').length === 1);
  await page.getByTestId('for-agents').scrollIntoViewIfNeeded();
  await until(() => named(seen, 'home_section_view').some(p => p.section === 'for-ai-agents'));
  await page.getByTestId('home-card-startHere').click();
  await page.waitForURL(/\/docs\/start$/);
  await page.waitForSelector('html[data-boot-ms]');
  await until(() => named(seen, 'page_view').length === 2);
  await page.getByTestId('helpful-yes').click();
  await until(() => named(seen, 'page_vote_up').length === 1);

  const [home, start] = named(seen, 'page_view');
  expect(home).toMatchObject({ page_location: `${PRODUCTION}/docs`, page_referrer: '' });
  expect(start).toMatchObject({ page_location: `${PRODUCTION}/docs/start`, page_title: expect.stringMatching(/^Run your first Exact app/) });
  expect(named(seen, 'home_click')[0]).toEqual({ page_location: `${PRODUCTION}/docs`, page_title: expect.any(String), section: 'explore-the-docs', link_text: expect.stringContaining('Run your first app'), link_url: `${PRODUCTION}/docs/start` });
  expect(named(seen, 'page_vote_up')).toEqual([{ page_location: `${PRODUCTION}/docs/start`, page_title: start.page_title, event_category: 'Page vote', value: '/docs/start' }]);
  expect(seen.elsewhere).toEqual([]);
  expect(await page.context().cookies()).toEqual([]);
}));

registerWebMcpTests({ dist, withPage, withProduction, visitProduction, visitWithTools, until, named, production: PRODUCTION });

test('analytics posts nothing away from exact.expo.dev, or under Global Privacy Control', async () => {
  for (const [label, open] of [
    ['a local build', page => visit(page, '/docs/start')],
    ['Global Privacy Control', async page => {
      await page.addInitScript(() => Object.defineProperty(Navigator.prototype, 'globalPrivacyControl', { get: () => true }));
      await visitProduction(page, '/docs/start');
    }],
  ]) {
    await withPage({}, async page => {
      const seen = await withProduction(page);
      const posts = [];
      page.on('request', request => { if (request.method() === 'POST') posts.push(request.url()); });
      await open(page);
      await page.getByTestId('helpful-no').click();
      await page.waitForFunction(() => document.querySelector('script[src^="/assets/analytics"]'));
      expect({ label, events: seen.events, posts }).toEqual({ label, events: [], posts: [] });
    });
  }
});
