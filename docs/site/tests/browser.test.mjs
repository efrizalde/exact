import { afterAll, beforeAll, expect, test } from 'bun:test';
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createServer } from 'node:http';
import { resolve } from 'node:path';
import { networkInterfaces } from 'node:os';
import { pollUntil, suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { serveBuildTree } from '../../../host/web/serve.mjs';
import { releaseStatePrefix } from '../../../host/web-js/glue.mjs';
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

const dist = resolve(import.meta.dir, '../dist');
let browser, server, origin;

beforeAll(async () => {
  if (!existsSync(resolve(dist, 'llms.txt'))) throw new Error('run bun run build in docs/site before the browser tests');
  server = createServer((request, response) => serveBuildTree(dist, request, response));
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
  if (interactive) await page.waitForSelector('#exact-root[data-boot-ms]');
  await page.evaluate(() => document.fonts.ready);
}

async function withPage(options, run) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, ...options });
  context.setDefaultTimeout(15000);
  try { await run(await context.newPage()); } finally { await context.close(); }
}

async function headingInView(page) {
  await page.waitForFunction(() => {
    const box = document.querySelector('[data-testid="h-a-deep-link"]').getBoundingClientRect();
    return box.top >= 0 && box.bottom <= innerHeight;
  });
}

registerFragmentLinkTests({ visit, withPage, headingInView });
registerVersioningTests({ visit, withPage });

test('a fragment survives initial page activation', () => withPage({}, async page => {
  await page.clock.install();
  await visit(page, '/docs/recipes/website#a-deep-link');
  await page.clock.runFor(350);
  await headingInView(page);
}));

// The article is the document's scroller, so the browser's scroll bar and toolbars follow it. The browser restores a
// Back's place before the page returned to has its article, which would cut a deep place on a long page, returned to
// from a short one, to the short one's end: the runtime puts it back once the article is in.
test('the document scrolls the article under the fixed sidebar, a page opened from it starts at its top, and Back and Forward return to their places', () => withPage({}, async page => {
  await visit(page, '/docs/recipes/combobox');
  const sidebar = await page.getByTestId('sidebar-shown').boundingBox();
  await page.mouse.move(700, 500);
  await page.mouse.wheel(0, 1500);
  await page.waitForFunction(() => scrollY === 1500);
  expect(await page.getByTestId('sidebar-shown').boundingBox()).toEqual(sidebar);
  await page.getByTestId('nav-recipeFloatingWindow').click();
  await page.waitForURL('**/docs/recipes/floating-window');
  await page.getByTestId('crumb-current').filter({ hasText: 'floating Mac window' }).waitFor();
  expect(await page.evaluate(() => scrollY)).toBe(0);
  await page.evaluate(() => scrollTo(0, 60));
  await page.waitForFunction(() => scrollY === 60);
  await page.goBack();
  await page.waitForFunction(() => location.pathname === '/docs/recipes/combobox' && scrollY === 1500);
  await page.goForward();
  await page.waitForFunction(() => location.pathname === '/docs/recipes/floating-window' && scrollY === 60);
}));

// A page opened at a fragment and left in the task that scrolled it: Back returns to where it was left, not to the
// place fragment.js last heard from a scroll event.
test('Back to a page opened at a fragment returns to where it was left', () => withPage({}, async page => {
  await visit(page, '/docs/recipes/website#a-deep-link');
  await page.waitForFunction(() => !!globalThis.exact?.fragment);
  // Scrolled to 300 and its scroll event heard, which comes with the next frame
  await page.evaluate(async () => {
    scrollTo(0, 300);
    for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame);
  });
  await page.evaluate(() => { scrollTo(0, 650); document.querySelector('[data-testid="nav-recipeWebsiteHosting"]').click(); });
  await page.waitForURL('**/docs/recipes/website-hosting');
  await page.getByTestId('crumb-current').filter({ hasText: 'serving and hosting' }).waitFor();
  await page.goBack();
  await page.waitForFunction(() => location.hash === '#a-deep-link' && scrollY === 650);
  // Still there once fragment.js, which puts its own places back two frames after a traversal, has had its turn
  expect(await page.evaluate(async () => {
    for (let i = 0; i < 10; i++) await new Promise(requestAnimationFrame);
    return scrollY;
  })).toBe(650);
}));

for (const interactive of [true, false]) test(`at a phone's width a fragment opens its heading below the top bar ${interactive ? 'after activation' : 'without JavaScript'}`, () => withPage({ viewport: { width: 390, height: 844 }, javaScriptEnabled: interactive }, async page => {
  await visit(page, '/docs/recipes/website#a-deep-link', interactive);
  // Boxes read through the protocol, which needs no script in the page; with JavaScript the runtime scrolls once the
  // page's data has arrived
  const below = async () => {
    const bar = await page.locator('header').boundingBox(), heading = await page.getByTestId('h-a-deep-link').boundingBox();
    return [Math.round(heading.y - (bar.y + bar.height)) >= 0, heading.y < bar.y + bar.height + 8];
  };
  expect(await pollUntil(below, ([clear, close]) => clear && close, { bound: 5000 })).toEqual([true, true]);
}));

test('the main container keeps equal top, right and bottom margins in the wide layout, and fragments clear its top border', () => withPage({}, async page => {
  await visit(page, '/docs/recipes/website#the-markup');
  const read = () => page.evaluate(() => {
    const frame = document.querySelector('[data-testid="page-frame"]').getBoundingClientRect();
    const heading = document.querySelector('[data-testid="h-the-markup"]').getBoundingClientRect();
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

// An iPhone in landscape, its sensor housing on the left (insets emulated through the Chrome DevTools Protocol): the
// sidebar's links and the rail's Show control lie clear of the left inset, and the article beside them does not add it.
test('in landscape the sidebar and its rail keep their controls clear of the left safe area', () => withPage({ viewport: { width: 874, height: 390 } }, async page => {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Emulation.setSafeAreaInsetsOverride', { insets: { left: 60, right: 60, top: 0, bottom: 21 } });
  await visit(page, '/docs/recipes/combobox');
  const sidebar = await page.getByTestId('sidebar-shown').boundingBox();
  const link = await page.locator('[data-testid="sidebar-shown"] a[href="/docs/recipes/combobox"]').boundingBox();
  const heading = await page.locator('h1').boundingBox();
  expect([link.x >= 60, Math.round(sidebar.width), heading.x - (sidebar.x + sidebar.width) < 60]).toEqual([true, 266 + 60, true]);
  await page.getByTestId('sidebar-hide').click();
  await page.waitForFunction(() => document.querySelector('[data-testid="sidebar-rail-shown"]')?.getBoundingClientRect().width >= 48 + 60);
  expect((await page.getByTestId('sidebar-show').boundingBox()).x >= 60).toBe(true);
}));

test('the sidebar can be shown after a full reload with it hidden', () => withPage({}, async page => {
  const { app } = JSON.parse(readFileSync(resolve(dist, '.exact-build.json'), 'utf8'));
  await visit(page, '/docs/start');
  await page.getByTestId('sidebar-hide').click();
  await page.waitForFunction(key => localStorage.getItem(key) === 'false', releaseStatePrefix(app.id) + 'sidebar');
  await page.reload();
  await page.waitForSelector('#exact-root[data-boot-ms]');
  await page.getByTestId('sidebar-show').click();
  await page.waitForFunction(() => {
    const sidebar = document.querySelector('[data-testid="sidebar-shown"]');
    return sidebar && getComputedStyle(sidebar).visibility === 'visible' && sidebar.getBoundingClientRect().width > 200;
  });
  await page.getByTestId('nav-recipeWebsite').click();
  await page.getByTestId('h-a-deep-link').waitFor();
  expect(new URL(page.url()).pathname).toBe('/docs/recipes/website');
}));

test('hiding and showing the sidebar keeps rail icons on-screen, avoids sidebar-rail overlap, stays behind the frame, and moves the article monotonically', async () => {
  const sampleMotion = async (page, trigger, settled) => {
    const startMainX = await page.getByTestId('page').evaluate(el => el.getBoundingClientRect().left);
    await page.evaluate(() => {
      window.__motionSamples = [];
      window.__sampling = true;
      const read = () => {
        const sidebar = document.querySelector('[data-testid="sidebar-shown"], [data-testid="sidebar-hidden"]');
        const rail = document.querySelector('[data-testid="sidebar-rail"], [data-testid="sidebar-rail-shown"]');
        const frame = document.querySelector('[data-testid="page-frame"]');
        const main = document.querySelector('[data-testid="page"]');
        const railIcons = [...document.querySelectorAll('[data-testid="sidebar-show"] img, [data-testid="search-rail"] img')]
          .map(img => img.getBoundingClientRect().left);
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
        && Number(getComputedStyle(document.querySelector('[data-testid="sidebar-rail-shown"]')).opacity) === 1,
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
        if (s.sidebarRight > 0) expect([direction, Math.min(s.sidebarOpacity, s.railOpacity) < 0.15]).toEqual([direction, true]);
        expect([direction, s.sidebarRight <= s.frameLeft + 1]).toEqual([direction, true]);
        expect([direction, s.mainLeft >= low - 1 && s.mainLeft <= high + 1]).toEqual([direction, true]);
      }
    }
  });

  await withPage({ reducedMotion: 'reduce' }, async page => {
    await visit(page, '/docs/start');
    await page.getByTestId('sidebar-hide').click();
    await page.waitForFunction(() => Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left) === 56);
    const runningLayout = await page.evaluate(() => document.getAnimations().filter(a => a.id === 'exact-layout-move').length);
    expect(runningLayout).toBe(0);
    await page.getByTestId('sidebar-show').click();
    await page.waitForFunction(() => Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left) === 266);
    expect(await page.evaluate(() => document.getAnimations().filter(a => a.id === 'exact-layout-move').length)).toBe(0);
  });
});

test('toggling the sidebar keeps the page frame pinned when scrolled, avoids narrow-desktop overflow, and preserves pre-paint alignment', async () => {
  const sampleFrame = async (page, trigger, settled) => {
    await page.evaluate(() => {
      window.__frameSamples = [];
      window.__samplingFrame = true;
      const read = () => {
        const frame = document.querySelector('[data-testid="page-frame"]');
        const stand = frame?.previousElementSibling?.hasAttribute('data-exiting') ? frame.previousElementSibling : null;
        const shown = (stand?.firstElementChild ?? frame).getBoundingClientRect();
        const main = document.querySelector('[data-testid="page"]').getBoundingClientRect();
        const tocEl = document.querySelector('[data-testid="toc"]');
        const toc = tocEl && tocEl.getBoundingClientRect().width > 0 ? tocEl.getBoundingClientRect() : null;
        window.__frameSamples.push({
          standPosition: stand ? getComputedStyle(stand).position : null,
          standZIndex: stand ? getComputedStyle(stand).zIndex : null,
          top: Math.round(shown.top),
          right: Math.round(shown.right), edge: Math.round(document.documentElement.getBoundingClientRect().right),
          bottom: Math.round(shown.bottom),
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
      await visit(page, '/docs/start');
      if (scrollY) await page.evaluate(y => window.scrollTo(0, y), scrollY);
      const close = await sampleFrame(
        page,
        () => page.getByTestId('sidebar-hide').click(),
        () => Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left) === 56
          && !document.querySelector('[data-testid="page-frame"]').previousElementSibling?.hasAttribute('data-exiting'),
      );
      const open = await sampleFrame(
        page,
        () => page.getByTestId('sidebar-show').click(),
        () => Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left) === 266
          && !document.querySelector('[data-testid="page-frame"]').previousElementSibling?.hasAttribute('data-exiting'),
      );
      for (const [direction, samples] of [['close', close], ['open', open]]) {
        for (const s of samples) {
          if (s.standPosition) expect([label, direction, s.standPosition, s.standZIndex !== '-1']).toEqual([label, direction, 'fixed', true]);
          expect([label, direction, s.top, s.right, s.bottom]).toEqual([label, direction, 16, s.edge - 16, viewport.height - 16]);
          expect([label, direction, s.mainRight <= s.right]).toEqual([label, direction, true]);
          if (s.tocLeft !== null) expect([label, direction, s.mainRight <= s.tocLeft]).toEqual([label, direction, true]);
        }
      }
    });
  }

  // Reloading with the sidebar hidden paints the frame and article in their collapsed places before hydration.
  await withPage({}, async page => {
    await visit(page, '/docs/start');
    await page.getByTestId('sidebar-hide').click();
    await page.waitForFunction(() => Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left) === 56);
    const release = Promise.withResolvers();
    await page.route(/\/[A-Za-z0-9_-]+\.js$/, async route => {
      await release.promise;
      await route.continue();
    });
    try {
      await page.goto(origin + '/docs/start', { waitUntil: 'domcontentloaded' });
      const prepaint = await page.evaluate(() => ({
        booted: document.getElementById('exact-root').hasAttribute('data-boot-ms'),
        frameLeft: Math.round(document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().left),
        mainLeft: Math.round(document.querySelector('[data-testid="page"]').getBoundingClientRect().left),
      }));
      release.resolve();
      await page.waitForSelector('#exact-root[data-boot-ms]');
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
  await visit(page, '/docs/reference/contract-grammar');
  const rows = await page.locator('[data-testid^="nav-toggle-"]').evaluateAll(toggles => toggles.map(toggle => {
    const chevron = toggle.querySelector('img');
    const padRight = parseFloat(getComputedStyle(toggle).paddingRight) + parseFloat(getComputedStyle(toggle).borderRightWidth);
    return [toggle.textContent.trim(), Math.round(toggle.getBoundingClientRect().right - chevron.getBoundingClientRect().right - padRight)];
  }));
  expect(rows.map(([title]) => title)).toContain('Exact developer reference');
  expect(rows).toEqual(rows.map(([title]) => [title, 0]));
}));

test("a sidebar group's row highlights end to end under the pointer, chevron included, in light and dark", async () => {
  for (const colorScheme of ['light', 'dark']) await withPage({ colorScheme }, async page => {
    await visit(page, '/docs/learn/contract-for-humans');
    const pixel = (x, y) => page.screenshot({ clip: { x, y, width: 1, height: 1 } });
    // The guide this page belongs to is the active collapsed row; the other is not.
    for (const route of ['contractForHumans', 'contractForAgents']) {
      const row = await page.getByTestId(`nav-toggle-${route}`).boundingBox();
      const edges = () => Promise.all([
        pixel(row.x + 4, row.y + 3),
        pixel(row.x + row.width / 2, row.y + 3),
        pixel(row.x + row.width - 5, row.y + 3),
      ]);
      await page.mouse.move(0, 0);
      const [rest] = await edges();
      for (const x of [row.x + 24, row.x + row.width - 16]) {
        await page.mouse.move(x, row.y + row.height / 2);
        const [first, ...others] = await edges();
        expect([colorScheme, route, first.equals(rest)]).toEqual([colorScheme, route, false]);
        expect([colorScheme, route, others.map(other => other.equals(first))]).toEqual([colorScheme, route, [true, true]]);
      }
    }
  });
});

test("a sidebar group row opens its Overview link and both show focus rings from the keyboard", () => withPage({}, async page => {
  await visit(page, '/docs/learn/contract-for-humans');
  await page.getByTestId('nav-toggle-contractForAgents').focus();
  const ring = () => page.evaluate(() => {
    const focused = document.activeElement, style = getComputedStyle(focused);
    return [focused.dataset.testid, focused.matches(':focus-visible') && style.outlineStyle !== 'none' && parseFloat(style.outlineWidth) > 0];
  });
  const first = await ring();
  await page.keyboard.press('Enter');
  await page.getByTestId('nav-open-contractForAgents').waitFor();
  await page.keyboard.press('Tab');
  const second = await ring();
  expect([first, second]).toEqual([['nav-toggle-contractForAgents', true], ['nav-contractForAgents', true]]);
  await page.keyboard.press('Enter');
  await page.waitForURL('**/docs/learn/contract-for-agents');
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
    for (const path of ['/docs/reference/contract-grammar', '/docs/start']) {
      await visit(page, path);
      expect([path, await gaps(page, '')]).toEqual([path, [10, 10]]);
    }
  });

  await withPage({ viewport: { width: 390, height: 844 } }, async page => {
    await visit(page, '/docs/reference/contract-grammar');
    await page.getByTestId('menu').click();
    await page.getByTestId('site-menu').waitFor({ state: 'visible' });
    expect(await gaps(page, 'menu-')).toEqual([10, 10]);
  });
});

registerBottomDividerTests({ visit, withPage });
registerSidebarShadowTests({ visit, withPage });
registerScrollbarLayoutTests({ visit });

// The sidebar shows from `WIDE` and "On this page" beside the article from `ROOMY` (components/widths.contract)
const widths = readFileSync(resolve(import.meta.dir, '../components/widths.contract'), 'utf8');
const [WIDE, ROOMY] = ['wideFrom', 'roomyFrom'].map(name => Number(new RegExp(`^fn ${name}\\(\\): number = (\\d+)$`, 'm').exec(widths)?.[1]));
for (const interactive of [false, true]) {
  for (const width of [WIDE - 1, WIDE, WIDE + 1, ROOMY - 1, ROOMY, ROOMY + 1]) {
    test(`navigation and page actions are visible at ${width}px ${interactive ? 'after activation' : 'before JavaScript'}`, () =>
      withPage({ viewport: { width, height: 900 }, javaScriptEnabled: interactive }, async page => {
        await visit(page, '/docs/recipes/website', interactive);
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
          expect(new URL(page.url()).pathname).toBe('/docs/start');
        }
      }));
  }
}

test('copying delivers the onboarding prompt and the current article after navigation', () => withPage({}, async page => {
  await page.addInitScript(() => {
    window.clipboardWrites = [];
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: text => { window.clipboardWrites.push(text); return Promise.resolve(); } },
    });
  });
  await visit(page, '/docs/start');
  await page.getByTestId('agent-prompt-copy').click();
  await page.waitForFunction(() => window.clipboardWrites.length === 1);
  const prompt = await page.evaluate(() => window.clipboardWrites[0]);
  expect(prompt).toContain('Exact');
  expect(prompt).toContain('setup --check');
  expect(prompt).toContain('feedback note');
  expect(prompt).toContain('https://github.com/expo/exact/blob/main/docs/start-here.md');
  expect(prompt).not.toContain('docs.exact.example');

  await page.getByTestId('actions').click();
  await page.getByTestId('copy-markdown').click();
  await page.waitForFunction(() => window.clipboardWrites.length === 2);
  expect(await page.evaluate(() => window.clipboardWrites[1])).toStartWith('# Start here: building an app with Exact');
  await page.getByTestId('nav-recipeWebsite').click();
  await page.getByTestId('h-a-deep-link').waitFor();
  await page.getByTestId('actions').click();
  await page.getByTestId('copy-markdown').click();
  await page.waitForFunction(() => window.clipboardWrites.length === 3);
  const markdown = await page.evaluate(() => window.clipboardWrites[2]);
  expect(markdown).toStartWith('# Recipe: a website');
  expect(markdown).toContain('## A deep link');
  expect(markdown).not.toContain('# Start here: building an app with Exact');
}));

const headTags = page => page.evaluate(() => [...document.head.children].filter(tag => tag.localName !== 'style').map(tag => tag.outerHTML).sort());
const headBecomes = (page, expected) => pollUntil(() => headTags(page), found => Bun.deepEquals(found, expected), { bound: 5000 });

test('after a link opens another page, also from the 404 page, and after Back, every head tag but the style sheets is the one a direct load of that page has', () => withPage({}, async page => {
  const openWebsiteFrom = async path => {
    await visit(page, path);
    const direct = await headTags(page);
    await page.getByTestId('nav-recipeWebsite').click();
    await page.waitForURL('**/docs/recipes/website');
    return direct;
  };
  await visit(page, '/docs/recipes/website');
  const website = await headTags(page);
  const home = await openWebsiteFrom('/docs');
  expect(await headBecomes(page, website)).toEqual(website);
  await page.goBack();
  await page.waitForURL(url => new URL(url).pathname === '/docs');
  expect(await headBecomes(page, home)).toEqual(home);
  await openWebsiteFrom('/no-such-page');
  expect(await headBecomes(page, website)).toEqual(website);
}));

test('a late failed answer for a page the reader left and opened again does not take its head tags away', () => withPage({}, async page => {
  await visit(page, '/docs/recipes/website');
  const website = await headTags(page);
  let answerFirst, firstAnswered;
  const released = new Promise(resolve => { answerFirst = resolve; });
  const answered = new Promise(resolve => { firstAnswered = resolve; });
  await page.route('**/assets/head/docs/recipes/website.json', async route => {
    await released;
    await route.fulfill({ status: 503 });
    firstAnswered();
  }, { times: 1 });
  await visit(page, '/docs');
  for (const [testId, path] of [['nav-recipeWebsite', '/docs/recipes/website'], ['nav-startHere', '/docs/start'], ['nav-recipeWebsite', '/docs/recipes/website']]) {
    await page.getByTestId(testId).click();
    await page.waitForURL(`**${path}`);
  }
  expect(await headBecomes(page, website)).toEqual(website);
  answerFirst();
  await answered;
  await page.evaluate(() => new Promise(requestAnimationFrame));
  expect(await headTags(page)).toEqual(website);
}));

test('small labels have at least 4.5:1 contrast in light and dark (WCAG 1.4.3)', async () => {
  for (const colorScheme of ['light', 'dark']) await withPage({ colorScheme }, async page => {
    await visit(page, '/docs/recipes/website');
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
    await page.getByTestId('search-section-Get started').waitFor();
    const inDialog = await ratios(['Home › Get started', 'to select', 'to navigate', 'to close', 'Search by'].map(text => ['dialog', text]));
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
  const { app } = JSON.parse(readFileSync(resolve(dist, '.exact-build.json'), 'utf8'));
  const prefix = releaseStatePrefix(app.id), legacy = ['exact.state.theme', 'exact.state.#scheme'];
  await page.goto(origin + '/llms.txt');
  await page.evaluate(keys => keys.forEach(key => localStorage.setItem(key, '"dark"')), legacy);

  async function check(choice, scheme) {
    await page.route('**/*.js', route => route.abort());
    await visit(page, '/docs/start', false);
    expect(await page.locator('#exact-root').getAttribute('data-boot-ms')).toBeNull();
    expect(await page.evaluate(() => document.documentElement.style.colorScheme)).toBe(scheme);
    await page.unroute('**/*.js');

    await visit(page, '/docs/start');
    expect(await page.getByTestId(`theme-${choice}`).getAttribute('aria-checked')).toBe('true');
    expect(await page.evaluate(() => document.documentElement.style.colorScheme)).toBe(scheme);
  }

  await check('system', '');
  await page.getByTestId('theme-dark').click();
  await page.waitForFunction(key => localStorage.getItem(key) === '"dark"', prefix + '#scheme');
  await check('dark', 'dark');
  await page.getByTestId('theme-system').click();
  await page.waitForFunction(key => localStorage.getItem(key) === null, prefix + '#scheme');
  await check('system', '');
  expect(await page.evaluate(keys => keys.map(key => localStorage.getItem(key)), legacy)).toEqual(['"dark"', '"dark"']);
}));

test('a late Copy markdown answer copies nothing after a later copy or a page change', () => withPage({}, async page => {
  await page.addInitScript(() => {
    window.clipboardWrites = [];
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText: text => { window.clipboardWrites.push(text); return Promise.resolve(); } },
    });
  });
  let held = Promise.withResolvers();
  await page.route('**/assets/markdown/*.md', route => held.resolve(route));
  const askMarkdown = async () => {
    held = Promise.withResolvers();
    await page.getByTestId('actions').click();
    await page.getByTestId('copy-markdown').click();
    // The menu stays open to show its tick, over the prompt's Copy button: a reader closes it first
    await page.keyboard.press('Escape');
    return held.promise;
  };
  const release = async route => {
    const answered = page.waitForResponse(response => response.request() === route.request());
    await route.continue();
    await (await answered).finished();
    await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
  };
  await visit(page, '/docs/start');

  const beforeCopy = await askMarkdown();
  await page.getByTestId('agent-prompt-copy').click();
  await page.waitForFunction(() => window.clipboardWrites.length === 1);
  await release(beforeCopy);
  expect(await page.evaluate(() => window.clipboardWrites.length)).toBe(1);
  expect(await page.getByTestId('copy-markdown').textContent()).toBe('Copy markdown');

  const beforeNavigation = await askMarkdown();
  await page.getByTestId('nav-recipeWebsite').click();
  await page.getByTestId('h-a-deep-link').waitFor();
  await release(beforeNavigation);
  expect(await page.evaluate(() => window.clipboardWrites.length)).toBe(1);
  expect(await page.getByTestId('copy-markdown').textContent()).toBe('Copy markdown');
}));

for (const kind of ['table of contents', 'permalink']) {
  test(`${kind} URLs retain their article without JavaScript`, () => withPage({ javaScriptEnabled: false }, async page => {
    await visit(page, '/docs/recipes/website', false);
    const link = kind === 'table of contents'
      ? page.getByTestId('toc').locator('a').filter({ hasText: 'A deep link' })
      : page.getByTestId('h-a-deep-link').locator('..').getByRole('link', { name: 'Link to this section' });
    const href = await link.evaluate(a => a.href);
    expect(new URL(href).pathname).toBe('/docs/recipes/website');
    const opened = await page.context().newPage();
    await opened.goto(href);
    await headingInView(opened);
    expect(new URL(opened.url()).hash).toBe('#a-deep-link');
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
  const response = await fetch(origin + '/docs/start', { headers: { Accept: 'text/markdown' } });
  expect(response.headers.get('content-type')).toContain('text/markdown');
  const instructions = (await response.text()).match(/<AgentInstructions>([\s\S]*?)<\/AgentInstructions>/)?.[1] ?? '';
  expect(instructions).toContain('bun exact.mjs feedback status');
  expect(instructions).toContain('bun exact.mjs feedback note');
  expect(instructions).toContain('never');
  expect(instructions).toContain('EXACT_FEEDBACK=0');
  expect(instructions).not.toContain('npx');
  expect(instructions).not.toContain('curl');
});

function readSetupPrompt() {
  const markdown = readFileSync(resolve(import.meta.dir, '../pages/home.md'), 'utf8');
  return markdown.match(/^```prompt [^\n]*\n([\s\S]*?)\n```$/m)[1];
}

test('the home page copies the instruction to read the repository guide, and the whole setup prompt from its collapsed frame', () => withPage({}, async page => {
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
  expect(guide).toContain('https://github.com/expo/exact/blob/main/docs/start-here.md');

  const setup = page.getByTestId('setup');
  const setupPrompt = readSetupPrompt();
  expect(await setup.getByTestId('setup-prompt').count()).toBe(1);
  expect(await setup.getByTestId('setup-prompt').textContent()).toBe(setupPrompt.split('\n\n').slice(0, 3).join('\n\n'));
  expect(await setup.getByTestId('setup-prompt-full').count()).toBe(0);
  await setup.getByTestId('copy').click();
  await page.waitForFunction(previous => window.copiedText !== previous, guide);
  expect(await page.evaluate(() => window.copiedText)).toBe(setupPrompt);
}));

registerAgentPillTests({ visit, withPage });
registerArticleLayoutTests({ visit, withPage });

test('without JavaScript the setup prompt links to the home page\'s Markdown, which holds all of it', () => withPage({ javaScriptEnabled: false }, async page => {
  await visit(page, '/docs', false);
  const opened = page.context().waitForEvent('page');
  await page.getByTestId('setup').getByRole('link', { name: 'View markdown' }).click();
  const markdown = await opened;
  await markdown.waitForURL(origin + '/docs.md');
  expect(await markdown.locator('body').innerText()).toContain(readSetupPrompt());
}));

test('the prompt follows every introductory paragraph', () => withPage({}, async page => {
  await visit(page, '/docs/recipes/porting-and-release');
  const last = page.getByText('What ships.', { exact: true });
  await last.waitFor();
  expect(await last.evaluate(e => !!(e.compareDocumentPosition(document.querySelector('[data-testid="agent-prompt-copy"]')) & Node.DOCUMENT_POSITION_FOLLOWING))).toBe(true);
}));

for (const path of ['/docs/start?from=https%3A%2F%2Fevil.example%2Flogin', '/docs/recipes/website?from=%2Fstart-here']) {
  test(`the redirect banner rejects an unrelated source on ${path}`, () => withPage({}, async page => {
    await visit(page, path);
    await page.getByRole('heading', { level: 1, name: path.startsWith('/docs/start') ? 'Start here: building an app with Exact' : 'Recipe: a website', exact: true }).waitFor();
    expect(await page.getByTestId('redirected').count()).toBe(0);
  }));
}

test('a page module is fetched when opened, and a failed download offers to try again, not a 404', () => withPage({}, async page => {
  await visit(page, '/no-such-page');
  await page.getByTestId('not-found').waitFor();
  const chunk = /\/recipeWebsite-[\w-]+\.js$/, requested = [];
  page.on('request', request => { if (chunk.test(request.url())) requested.push(request.url()); });
  // A page's authored `import()` module is fetched when opened, not prepared on visit.
  await visit(page, '/docs/start');
  expect(await page.evaluate(() => [...document.querySelectorAll('link[rel=modulepreload]')].some(l => /\/recipeWebsite-[\w-]+\.js$/.test(l.href)))).toBe(false);
  expect(requested).toEqual([]);
  await page.route(chunk, route => route.abort('internetdisconnected'));
  await page.getByTestId('nav-recipeWebsite').click();
  await page.getByTestId('load-failed').waitFor();
  expect(requested.length).toBeGreaterThan(0);
  expect(await page.getByTestId('not-found').count()).toBe(0);
  expect(new URL(page.url()).pathname).toBe('/docs/recipes/website');
  await page.unroute(chunk);
  await page.getByTestId('load-retry').click();
  await page.getByTestId('h-a-deep-link').waitFor();
  expect(await page.getByTestId('load-failed').count()).toBe(0);
}));

test('navigating to another page keeps the mounted outgoing page until the incoming page lands, without remounting stale blocks or carrying its canonical link', () => withPage({}, async page => {
  await visit(page, '/docs/start');
  await page.evaluate(() => scrollTo(0, 420));
  const startTitle = await page.title();
  const release = Promise.withResolvers();
  await page.route(websiteChunk, async route => {
    await release.promise;
    await route.continue();
  });
  await page.evaluate(() => {
    window.__startH1 = document.querySelector('main h1');
    window.__addedBlocks = 0;
    const count = node => {
      if (node.nodeType !== 1) return;
      if (node.dataset?.testid?.startsWith('block-')) window.__addedBlocks++;
      window.__addedBlocks += node.querySelectorAll('[data-testid^="block-"]').length;
    };
    window.__blockObserver = new MutationObserver(records => {
      for (const r of records) for (const n of r.addedNodes) count(n);
    });
    window.__blockObserver.observe(document.getElementById('exact-root'), { childList: true, subtree: true });
  });
  try {
    await page.getByTestId('nav-recipeWebsite').click();
    await page.waitForURL('**/docs/recipes/website');
    await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
    expect(await page.evaluate(() => ({
      title: document.title,
      canonical: [...document.querySelectorAll('link[rel="canonical"]')].map(link => link.getAttribute('href')),
      sameH1: document.querySelector('main h1') === window.__startH1,
      scrollY,
      addedBlocks: window.__addedBlocks,
    }))).toEqual({
      title: startTitle,
      canonical: [],
      sameH1: true,
      scrollY: 420,
      addedBlocks: 0,
    });
    release.resolve();
    await page.getByTestId('h-a-deep-link').waitFor();
    const afterForward = await page.evaluate(() => ({
      title: document.title,
      canonical: [...document.querySelectorAll('link[rel="canonical"]')].map(link => link.getAttribute('href')),
      scrollY,
      blocks: document.querySelectorAll('[data-testid^="block-"]').length,
      addedBlocks: window.__addedBlocks,
    }));
    expect(afterForward.title).toStartWith('Recipe: a website');
    expect(afterForward.canonical).toEqual([`${site.origin}/docs/recipes/website`]);
    expect(afterForward.scrollY).toBe(0);
    expect(afterForward.blocks).toBeGreaterThan(0);
    expect(afterForward.addedBlocks).toBe(afterForward.blocks);

    // Cached Back navigation also mounts only the returning page's blocks, never the outgoing page's.
    await page.evaluate(() => { window.__addedBlocks = 0; });
    await page.goBack();
    await page.getByRole('heading', { level: 1, name: 'Start here: building an app with Exact', exact: true }).waitFor();
    const afterBack = await page.evaluate(() => ({
      blocks: document.querySelectorAll('[data-testid^="block-"]').length,
      addedBlocks: window.__addedBlocks,
    }));
    expect(afterBack.blocks).toBeGreaterThan(0);
    expect(afterBack.addedBlocks).toBe(afterBack.blocks);
  } finally {
    release.resolve();
  }
}));

test('the Back and Forward buttons swap directly without blank frames, restore scroll and head, and handle in-flight navigations', () => withPage({}, async page => {
  const installCounters = () => page.evaluate(() => {
    window.__addedBlocks = 0;
    window.__blankFrames = 0;
    const count = node => {
      if (node.nodeType !== 1) return;
      if (node.dataset?.testid?.startsWith('block-')) window.__addedBlocks++;
      window.__addedBlocks += node.querySelectorAll('[data-testid^="block-"]').length;
    };
    window.__blockObserver?.disconnect();
    window.__blockObserver = new MutationObserver(records => {
      for (const r of records) for (const n of r.addedNodes) count(n);
    });
    window.__blockObserver.observe(document.getElementById('exact-root'), { childList: true, subtree: true });
    window.__watchBlank = true;
    const tick = () => {
      if (!document.querySelector('main h1')) window.__blankFrames++;
      if (window.__watchBlank) requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  const resetCounters = () => page.evaluate(() => { window.__addedBlocks = 0; window.__blankFrames = 0; });
  const readState = () => page.evaluate(() => ({
    pathname: location.pathname,
    title: document.title,
    canonical: [...document.querySelectorAll('link[rel="canonical"]')].map(link => link.getAttribute('href')),
    scrollY,
    blocks: document.querySelectorAll('[data-testid^="block-"]').length,
    addedBlocks: window.__addedBlocks,
    blankFrames: window.__blankFrames,
  }));

  await visit(page, '/docs/start');
  await page.evaluate(() => scrollTo(0, 420));
  await page.waitForFunction(() => scrollY === 420);
  await page.getByTestId('nav-recipeWebsite').click();
  await page.getByTestId('h-a-deep-link').waitFor();
  await page.evaluate(() => scrollTo(0, 260));
  await page.waitForFunction(() => scrollY === 260);
  await page.getByTestId('nav-agents').click();
  await page.getByRole('heading', { level: 1, name: 'Agent resources', exact: true }).waitFor();
  await page.evaluate(() => scrollTo(0, 180));
  await page.waitForFunction(() => scrollY === 180);

  await installCounters();
  await page.goBack();
  await page.waitForFunction(() => location.pathname === '/docs/recipes/website' && !!document.querySelector('[data-testid="h-a-deep-link"]') && scrollY === 260);
  const backToWebsite = await readState();
  expect(backToWebsite).toMatchObject({
    pathname: '/docs/recipes/website',
    canonical: [`${site.origin}/docs/recipes/website`],
    scrollY: 260,
    addedBlocks: backToWebsite.blocks,
    blankFrames: 0,
  });
  expect(backToWebsite.title).toStartWith('Recipe: a website');

  await resetCounters();
  await page.goBack();
  await page.waitForFunction(() => location.pathname === '/docs/start' && document.querySelector('main h1')?.textContent === 'Start here: building an app with Exact' && scrollY === 420);
  const backToStart = await readState();
  expect(backToStart).toMatchObject({
    pathname: '/docs/start',
    canonical: [`${site.origin}/docs/start`],
    scrollY: 420,
    addedBlocks: backToStart.blocks,
    blankFrames: 0,
  });
  expect(backToStart.title).toStartWith('Start here');

  await resetCounters();
  await page.goForward();
  await page.waitForFunction(() => location.pathname === '/docs/recipes/website' && !!document.querySelector('[data-testid="h-a-deep-link"]') && scrollY === 260);
  const forwardToWebsite = await readState();
  expect(forwardToWebsite).toMatchObject({
    pathname: '/docs/recipes/website',
    canonical: [`${site.origin}/docs/recipes/website`],
    scrollY: 260,
    addedBlocks: forwardToWebsite.blocks,
    blankFrames: 0,
  });

  // Pressing Back while an uncached forward chunk is still in flight keeps the mounted page untouched.
  const holdForward = Promise.withResolvers(), forwardDone = Promise.withResolvers();
  const startSiteChunk = /\/startHereSite-[\w-]+\.js$/;
  await page.route(startSiteChunk, async route => {
    await holdForward.promise;
    await route.continue().catch(() => {});
    forwardDone.resolve();
  });
  try {
    await page.evaluate(() => { window.__websiteH1 = document.querySelector('main h1'); window.__addedBlocks = 0; window.__blankFrames = 0; });
    await page.getByTestId('nav-startHereSite').click();
    await page.waitForURL('**/docs/start-site');
    await page.goBack();
    await page.waitForURL('**/docs/recipes/website');
    await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
    expect(await page.evaluate(() => ({
      sameH1: document.querySelector('main h1') === window.__websiteH1,
      canonical: [...document.querySelectorAll('link[rel="canonical"]')].map(link => link.getAttribute('href')),
      scrollY,
      addedBlocks: window.__addedBlocks,
      blankFrames: window.__blankFrames,
    }))).toEqual({
      sameH1: true,
      canonical: [`${site.origin}/docs/recipes/website`],
      scrollY: 260,
      addedBlocks: 0,
      blankFrames: 0,
    });
  } finally {
    holdForward.resolve();
    await forwardDone.promise;
    await page.unroute(startSiteChunk);
  }

  // Pressing Back after a reload when the earlier page's module is not cached holds the current page until it lands.
  await page.reload();
  await page.waitForSelector('#exact-root[data-boot-ms]');
  await page.getByTestId('h-a-deep-link').waitFor();
  const holdBack = Promise.withResolvers(), backDone = Promise.withResolvers();
  const startChunk = /\/startHere-[\w-]+\.js$/;
  await page.route(startChunk, async route => {
    await holdBack.promise;
    await route.continue().catch(() => {});
    backDone.resolve();
  });
  try {
    await installCounters();
    await page.evaluate(() => { window.__reloadedH1 = document.querySelector('main h1'); });
    const back = page.goBack();
    await page.waitForURL('**/docs/start');
    await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
    expect(await page.evaluate(() => ({
      sameH1: document.querySelector('main h1') === window.__reloadedH1,
      canonical: [...document.querySelectorAll('link[rel="canonical"]')].map(link => link.getAttribute('href')),
      addedBlocks: window.__addedBlocks,
      blankFrames: window.__blankFrames,
    }))).toEqual({
      sameH1: true,
      canonical: [],
      addedBlocks: 0,
      blankFrames: 0,
    });
    holdBack.resolve();
    await back;
    await page.getByRole('heading', { level: 1, name: 'Start here: building an app with Exact', exact: true }).waitFor();
    const afterReloadBack = await readState();
    expect(afterReloadBack).toMatchObject({
      pathname: '/docs/start',
      canonical: [`${site.origin}/docs/start`],
      addedBlocks: afterReloadBack.blocks,
      blankFrames: 0,
    });
  } finally {
    holdBack.resolve();
    await backDone.promise;
    await page.unroute(startChunk);
    await page.evaluate(() => { window.__watchBlank = false; });
  }
}));

registerDocsRouteTests({ visit, withPage, visitWithTools, headingInView, headTags, headBecomes, getOrigin: () => origin });

test('Open in AI uses the public page or its repository source', () => withPage({}, async page => {
  await visit(page, '/docs/recipes/website');
  await page.getByTestId('actions').click();
  const href = await page.getByTestId('open-chatgpt').getAttribute('href');
  const prompt = new URL(href).searchParams.get('q');
  if (site.origin) expect(prompt).toContain(site.origin + '/docs/recipes/website.md');
  else {
    expect(prompt).toContain('https://github.com/expo/exact/blob/main/docs/recipes/website.md');
  }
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

const searchHit = { objectID: '1', url: 'https://exact.expo.dev/docs/recipes/website#a-deep-link', hierarchy: { lvl0: 'Recipes', lvl1: 'Recipe: a website', lvl2: 'A deep link' } };
const searchHeaders = { 'access-control-allow-origin': '*', 'access-control-allow-headers': '*' };
const searchAnswer = JSON.stringify([{ title: 'Recipes > Recipe: a website > A deep link', path: '/docs/recipes/website#a-deep-link' }]);

test('search puts the reader\'s section first, then the others by name, each page with its description or matching text', () => withPage({}, async page => {
  const hit = (objectID, path, hierarchy, more) => ({ objectID, url: `https://exact.expo.dev${path}`, hierarchy, ...more });
  const game = { lvl0: 'Recipes', lvl1: 'Recipe: a game' };
  const requests = [];
  await page.route('https://*.algolia.net/**', route => {
    requests.push(route.request().postDataJSON());
    return route.fulfill({ headers: searchHeaders, json: { hits: [
      hit('1', '/docs/recipes/game#the-loop', { ...game, lvl2: 'The loop' }, { description: 'A starter game that plays.' }),
      hit('2', '/docs/learn/contract-for-humans', { lvl0: 'Learn', lvl1: 'Contract: a guide for humans' }, {
        description: 'The language of an Exact app.', _snippetResult: { content: { value: 'a \u0001game\u0002 loop' } } }),
      hit('3', '/docs/reference/game-pitfalls', { lvl0: 'Reference', lvl1: 'Pitfalls when writing Exact games' }, { _snippetResult: { content: { value: 'run new &lt;path&gt; --game' } } }),
      hit('4', '/docs/recipes/game', game, { description: 'A starter game that plays.' }),
    ] } });
  });
  await visit(page, '/docs/reference/game-pitfalls');
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByTestId('search-input').fill('game');
  await page.getByTestId('search-hit-3-page').waitFor();
  expect(requests.at(-1)).toMatchObject({ optionalFilters: ['section:"Reference"', 'mainSection:"Reference"'], sumOrFiltersScores: true });
  expect(await page.locator('[role="group"][data-testid^="search-section-"]').evaluateAll(groups => groups.map(group => group.getAttribute('aria-label')))).toEqual(['Reference', 'Home › Recipes', 'Learn']);
  expect(await page.getByTestId('search-hit-1-page').getAttribute('href')).toBe('/docs/recipes/game');
  expect(await page.getByTestId('search-hit-1-page').innerText()).toContain('A starter game that plays.');
  expect(await page.getByTestId('search-hit-1').getAttribute('href')).toBe('/docs/recipes/game#the-loop');
  expect(await page.getByTestId('search-hit-2-page').innerText()).toContain('a game loop');
  expect(await page.getByTestId('search-hit-3-page').innerText()).toContain('run new <path> --game');
}));

// Closing the dialog returns the focus to the button that opened it, where the browser finishes an Enter the app did
// not claim and opens the dialog again. The keyboard opens Search first, so that the button has the focus.
test('Enter on a search hit, and a click on one, open its page and leave Search closed', () => withPage({}, async page => {
  await visit(page, '/docs/recipes/combobox');
  const searchOpen = () => page.evaluate(() => document.getElementById('search').open);
  await page.getByTestId('search-open').focus();
  await page.keyboard.press('Enter');
  const chosen = await page.locator('#search-hits [aria-selected="true"]').getAttribute('href');
  await page.keyboard.press('Enter');
  await page.waitForURL(`**${chosen}`);
  expect(await searchOpen()).toBe(false);
  await page.getByTestId('search-open').click();
  const other = page.locator(`#search-hits [role="option"]:not([href="${chosen}"])`).first();
  const clicked = await other.getAttribute('href');
  await other.click();
  await page.waitForURL(`**${clicked}`);
  expect(await searchOpen()).toBe(false);
}));

test('a page offers its tools to a browser\'s agent, and each tool answers a call', () => withPage({}, async page => {
  await page.route('https://*.algolia.net/**', route => route.fulfill({ json: { hits: [searchHit] }, headers: searchHeaders }));
  const call = await visitWithTools(page);
  expect(await page.evaluate(() => window.offered.map(tool => [tool.name, tool.annotations.readOnlyHint]))).toEqual([
    ['search_docs', true], ['get_page_markdown', true], ['get_page_info', true], ['get_site_overview', true], ['list_sections', true], ['navigate_page', false]]);

  expect(await call('search_docs', { query: 'deep link', limit: 3 })).toMatchObject({
    outcome: 'ok', value: searchAnswer });
  expect((await call('get_page_markdown', { path: '', section: '' })).value).toStartWith('# Start here: building an app with Exact');
  expect((await call('get_page_markdown', { path: `${site.origin || origin}/docs/recipes/website.md`, section: 'a deep link' })).value).toStartWith('# Recipe: a website\n## A deep link');
  expect(JSON.parse((await call('get_page_info', { path: '/docs/recipes/website/' })).value)).toMatchObject({
    path: '/docs/recipes/website', title: 'Recipe: a website', modificationDate: expect.stringMatching(/^\d{4}-\d{2}-\d{2}$/),
    headings: expect.arrayContaining([{ level: 2, text: 'A deep link' }]) });
  expect((await call('get_site_overview', {})).value).toBe(readFileSync(resolve(dist, 'llms.txt'), 'utf8'));
  expect(JSON.parse((await call('list_sections', { area: '', section: '' })).value).map(area => area.area)).toEqual(['home', 'learn', 'reference']);
  expect(JSON.parse((await call('list_sections', { area: 'home', section: 'Get started' })).value)[0]).toEqual({
    section: 'Get started', title: 'Start here: building an app with Exact', path: '/docs/start' });
  expect(await call('get_page_markdown', { path: '/no-such-page', section: '' })).toMatchObject({ outcome: 'failed', value: expect.stringContaining('No page is at /no-such-page') });

  expect(await call('navigate_page', { path: '/docs/recipes/website' })).toMatchObject({ outcome: 'ok', value: 'Opened /docs/recipes/website.' });
  await page.getByTestId('h-a-deep-link').waitFor();
  expect(await call('navigate_page', { path: '/no-such-page' })).toMatchObject({ outcome: 'failed' });
  expect(new URL(page.url()).pathname).toBe('/docs/recipes/website');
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
  const input = { query: ' deep link ', limit: 3 };
  expect(await call('search_docs', input)).toMatchObject({ outcome: 'failed', value: 'Search answered 503.' });
  expect(await call('search_docs', input)).toMatchObject({ outcome: 'ok', value: searchAnswer });
  expect(requests).toEqual(Array(2).fill({
    query: 'deep link', hitsPerPage: 3, removeWordsIfNoResults: 'lastWords', removeStopWords: ['en'], queryLanguages: ['en'],
    analyticsTags: ['search_docs'],
  }));
}));

test('a table-of-contents link scrolls to its heading while a WebMCP search waits for its answer', () => withPage({}, async page => {
  let asked;
  const searching = new Promise(resolve => { asked = resolve; });
  await page.route('https://*.algolia.net/**', () => asked());
  const call = await visitWithTools(page, '/docs/recipes/website');
  call('search_docs', { query: 'deep link', limit: 3 }).catch(() => {});
  await searching;
  await page.locator('[data-testid="toc"] a[href="/docs/recipes/website#a-deep-link"]').click();
  await headingInView(page);
  expect(new URL(page.url()).hash).toBe('#a-deep-link');
}));

test('WebMCP search and section tools explain invalid inputs', () => withPage({}, async page => {
  const call = await visitWithTools(page);
  expect(await call('search_docs', { query: ' ', limit: 3 })).toMatchObject({ outcome: 'failed', value: 'query must not be empty.' });
  expect(await call('search_docs', { query: 'tabs', limit: 21 })).toMatchObject({ outcome: 'failed', value: 'limit must be a whole number from 1 to 20.' });
  expect(await call('list_sections', { area: 'unknown', section: '' })).toMatchObject({ outcome: 'failed', value: expect.stringContaining('No area is "unknown".') });
  expect(await call('list_sections', { area: 'home', section: 'unknown' })).toMatchObject({ outcome: 'failed', value: expect.stringContaining('No section of home is "unknown".') });
}));

test('WebMCP reads headings after an inline code span that starts with three backticks', () => withPage({}, async page => {
  const path = '/docs/reference/developer/generate-typescript-data-source-types';
  const call = await visitWithTools(page, path);
  const info = await call('get_page_info', { path });
  const section = await call('get_page_markdown', { path, section: 'What a data module can use' });
  expect(JSON.parse(info.value).headings).toContainEqual({ level: 2, text: 'What a data module can use' });
  expect(section).toMatchObject({ outcome: 'ok', value: expect.stringContaining('\n## What a data module can use\n') });
  await page.getByRole('heading', { level: 2, name: 'What a data module can use', exact: true }).waitFor();
  expect(await page.getByTestId('toc').getByRole('link', { name: 'What a data module can use', exact: true }).getAttribute('href')).toBe(`${path}#what-a-data-module-can-use`);
}));

test('WebMCP page info uses metadata and headings from one build', () => withPage({}, async page => {
  await page.route('**/assets/markdown/**/*.md', route => route.fulfill({ body: '# A newer recipe\n\n## A newer heading\n' }));
  await page.addInitScript(() => {
    const parse = Date.parse;
    Date.parse = value => String(value).endsWith(' UTC') ? NaN : parse(value);
  });
  const call = await visitWithTools(page);
  const pages = JSON.parse(readFileSync(resolve(import.meta.dir, '../content/pages.json'), 'utf8'));
  const { title, description, updated } = pages.find(page => page.route === 'recipeWebsite');
  const result = await call('get_page_info', { path: '/docs/recipes/website' });
  expect(result.outcome).toBe('ok');
  expect(JSON.parse(result.value)).toMatchObject({
    title, description, modificationDate: updated,
    headings: expect.arrayContaining([{ level: 2, text: 'A deep link' }]),
  });
}));

test('WebMCP rereads section offsets when a deployment replaces the Markdown', () => withPage({}, async page => {
  const body = '# A newer recipe\n\nAn introduction in the new build.\n\n## A setting\n\nNew text.\n\n## A deep link\n\nA separate section.\n';
  const digest = createHash('sha256').update(body).digest('hex');
  let metadataReads = 0;
  const requests = [];
  page.on('request', request => {
    const path = new URL(request.url()).pathname;
    if (path.startsWith('/assets/markdown/')) requests.push(path);
  });
  await page.route('**/assets/markdown/tools/recipeWebsite.json', route => {
    if (++metadataReads === 1) return route.continue();
    return route.fulfill({ json: { digest, headings: markdownHeadings(body) } });
  });
  await page.route('**/assets/markdown/recipeWebsite.md', route => route.fulfill({ body }));
  const call = await visitWithTools(page);
  expect(await call('get_page_markdown', { path: '/docs/recipes/website', section: 'A setting' })).toMatchObject({
    outcome: 'ok', value: '# A newer recipe\n## A setting\n\nNew text.',
  });
  expect(requests).toEqual([
    '/assets/markdown/tools/recipeWebsite.json', '/assets/markdown/recipeWebsite.md',
    '/assets/markdown/tools/recipeWebsite.json', '/assets/markdown/recipeWebsite.md',
  ]);
}));

test('WebMCP navigation is a consequential write', () => withPage({}, async page => {
  await visitWithTools(page);
  expect(await page.evaluate(() => window.offered.find(tool => tool.name === 'navigate_page').annotations)).toMatchObject({
    readOnlyHint: false, consequentialHint: true,
  });
}));

test('WebMCP navigation resolves paths against the published pages', () => withPage({}, async page => {
  const call = await visitWithTools(page);
  const cases = [
    ['/docs/recipes/website/#a-deep-link', 'ok', 'Opened /docs/recipes/website.', '/docs/recipes/website#a-deep-link'],
    ['', 'ok', 'Opened /docs/recipes/website.', '/docs/recipes/website#a-deep-link'],
    ['/start-here', 'ok', 'Opened /docs/start.', '/docs/start'],
    ['/_components', 'failed', expect.stringContaining('No page is at /_components.'), '/docs/start'],
    ['#a-deep-link', 'failed', expect.stringContaining('path must start with'), '/docs/start'],
    [`${site.origin || origin}/docs/recipes/website.md#a-deep-link`, 'ok', 'Opened /docs/recipes/website.', '/docs/recipes/website#a-deep-link'],
  ];
  for (const [path, outcome, value, location] of cases) {
    expect(await call('navigate_page', { path })).toMatchObject({ outcome, value });
    await page.waitForURL(origin + location);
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
    outcome: 'failed', value: expect.stringContaining('path must start with'),
  });
}));

test('WebMCP same-visit navigation keeps the helpful vote and active heading', () => withPage({}, async page => {
  const call = await visitWithTools(page, '/docs/recipes/website');
  await page.getByTestId('helpful-yes').click();
  const active = page.getByTestId('toc-active');
  const heading = await active.getAttribute('href');
  expect(await call('navigate_page', { path: '' })).toMatchObject({ outcome: 'ok', value: 'Opened /docs/recipes/website.' });
  expect(await page.evaluate(() => ({
    vote: document.querySelector('[data-testid="helpful-thanks"]')?.textContent,
    heading: document.querySelector('[data-testid="toc-active"]')?.getAttribute('href'),
  }))).toEqual({ vote: 'Thanks for the feedback.', heading });

  expect(await call('navigate_page', { path: '/docs/recipes/website#a-deep-link' })).toMatchObject({ outcome: 'ok' });
  await headingInView(page);
  expect(await page.getByTestId('helpful-thanks').textContent()).toBe('Thanks for the feedback.');
}));

const websiteChunk = /\/recipeWebsite-[\w-]+\.js$/;

test('WebMCP navigation retries the current page after a failed download', () => withPage({}, async page => {
  await page.route(websiteChunk, route => route.abort('internetdisconnected'));
  const call = await visitWithTools(page);
  const input = { path: '/docs/recipes/website' };
  const result = await call('navigate_page', input);
  await page.getByTestId('load-failed').waitFor();
  expect(result).toMatchObject({ outcome: 'failed', value: 'The page at /docs/recipes/website did not load.' });
  await page.unroute(websiteChunk);
  expect(await call('navigate_page', input)).toMatchObject({ outcome: 'ok', value: 'Opened /docs/recipes/website.' });
  await page.getByTestId('h-a-deep-link').waitFor();
}));

test('WebMCP navigation reports a pending current-page download that fails', () => withPage({}, async page => {
  const release = Promise.withResolvers();
  await page.addInitScript(() => sessionStorage.setItem('exact.generation-reload', '1'));
  await page.route(websiteChunk, async route => {
    await release.promise;
    await route.abort('internetdisconnected');
  });
  try {
    await visitWithTools(page);
    await page.getByTestId('nav-recipeWebsite').click();
    await page.waitForURL('**/docs/recipes/website');
    const invocation = await page.evaluateHandle(() => ({
      result: window.offered.find(tool => tool.name === 'navigate_page').execute({ path: '/docs/recipes/website#a-deep-link' }),
    }));
    await page.waitForURL('**/docs/recipes/website#a-deep-link');
    release.resolve();
    expect(await invocation.evaluate(({ result }) => result)).toMatchObject({
      outcome: 'failed', value: 'The page at /docs/recipes/website did not load.',
    });
    await page.getByTestId('load-failed').waitFor();
  } finally {
    release.resolve();
  }
}));

test('WebMCP navigation to a fragment just after the tools register ends at its heading on a slow download', () => withPage({}, async page => {
  await page.route(websiteChunk, async route => {
    await Bun.sleep(600);
    await route.continue();
  });
  await page.addInitScript(() => {
    Object.defineProperty(Document.prototype, 'modelContext', {
      configurable: true,
      value: { registerTool: tool => {
        if (tool.name === 'navigate_page') window.navigated = new Promise(done => setTimeout(() => done(tool.execute({ path: '/docs/recipes/website#a-deep-link' }))));
        return Promise.resolve();
      } },
    });
  });
  await visit(page, '/docs/start');
  expect(await page.evaluate(() => window.navigated)).toMatchObject({ outcome: 'ok', value: 'Opened /docs/recipes/website.' });
  await headingInView(page);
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
  expect(await navigate.evaluate(execute => execute({ path: '/docs/recipes/website' }))).toMatchObject({ outcome: 'refused', reason: 'unavailable' });
  expect(new URL(page.url()).pathname).toBe('/docs/start');
}));

test('WebMCP navigation is unavailable while the search dialog is modal', () => withPage({}, async page => {
  const call = await visitWithTools(page);
  const navigate = await page.evaluateHandle(() => window.offered.find(tool => tool.name === 'navigate_page').execute);
  await page.keyboard.press('ControlOrMeta+k');
  await page.getByTestId('search-input').waitFor({ state: 'visible' });
  const result = await navigate.evaluate(execute => execute({ path: '/docs/recipes/website' }));
  expect(result).toMatchObject({ outcome: 'refused', reason: 'unavailable' });
  expect(await page.evaluate(() => window.offered.some(tool => tool.name === 'navigate_page'))).toBe(false);
  expect(new URL(page.url()).pathname).toBe('/docs/start');

  await page.keyboard.press('Escape');
  await page.waitForFunction(() => window.offered.some(tool => tool.name === 'navigate_page'));
  expect(await call('navigate_page', { path: '/docs/recipes/website' })).toMatchObject({ outcome: 'ok' });
  await page.getByTestId('h-a-deep-link').waitFor();
}));

for (const mode of ['default', '--loopback', '--lan']) {
  test(`start serves the published site on the requested port (${mode})`, async () => {
    mkdirSync(resolve(import.meta.dir, '../../../target'), { recursive: true }); const fixture = mkdtempSync(resolve(import.meta.dir, '../../../target/docs-start-'));
    let child;
    try {
      cpSync(resolve(import.meta.dir, '..'), fixture, { recursive: true, preserveTimestamps: true, filter: path => !path.split('/').some(part => ['node_modules', 'target', '.exact'].includes(part)) });
      const reservation = createServer();
      await new Promise(resolve => reservation.listen(0, '0.0.0.0', resolve));
      const port = reservation.address().port;
      await new Promise(resolve => reservation.close(resolve));
      const command = JSON.parse(readFileSync(resolve(fixture, 'package.json'), 'utf8')).scripts.start.split(' ');
      expect(command.shift()).toBe('bun');
      command.push('--port', String(port), ...(mode === 'default' ? [] : [mode]));
      child = spawn(process.execPath, command, { cwd: fixture, env: { ...process.env, PORT: '0', EXACT_LOOPBACK: mode === '--lan' ? '1' : '0', CARGO_BUILD_JOBS: '2' }, stdio: ['ignore', 'pipe', 'pipe'] });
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
      const lan = Object.values(networkInterfaces()).flat().find(a => a && !a.internal && a.family === 'IPv4');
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
  ['/docs/recipes/permissions', 'error alert', '/docs/recipes/error-alert', 'Recipe: tell the person something failed'],
  ['/docs/recipes/app-json', 'Release', '/docs/recipes/porting-and-release', 'Recipe: porting an app, a release build, splitting the work'],
]) {
  test(`the short recipe label ${label} opens its titled page`, () => withPage({}, async page => {
    await visit(page, from);
    await page.getByRole('link', { name: label, exact: true }).click();
    await page.getByRole('heading', { name: title, level: 1, exact: true }).waitFor();
    expect(new URL(page.url()).pathname).toBe(path);
  }));
}

for (const path of ['/', '/docs', '/docs/recipes/website', '/learn/website-recipe', '/_components']) {
  test(`no link on ${path} takes the accent colour or an underline on hover`, () => withPage({}, async page => {
    await visit(page, path);
    const devtools = await page.context().newCDPSession(page);
    const { root } = await devtools.send('DOM.getDocument');
    await devtools.send('CSS.enable');
    const { nodeIds } = await devtools.send('DOM.querySelectorAll', { nodeId: root.nodeId, selector: '#exact-root a[data-view][href]' });
    expect(nodeIds.length).toBeGreaterThan(0);
    for (const nodeId of nodeIds) await devtools.send('CSS.forcePseudoState', { nodeId, forcedPseudoClasses: ['hover', 'focus-visible'] });
    const textLinks = await page.evaluate(() => {
      const accent = document.createElement('span');
      accent.style.color = 'var(--exact-accent, AccentColor)';
      document.getElementById('exact-root').append(accent);
      const drawnAsTextLink = a => getComputedStyle(a).color === getComputedStyle(accent).color || getComputedStyle(a).textDecorationLine.includes('underline');
      const links = [...document.querySelectorAll('#exact-root a[data-view][href]')].filter(a => !a.closest('[data-exact-text]') && drawnAsTextLink(a));
      accent.remove();
      return links.map(a => a.getAttribute('href'));
    });
    expect(textLinks).toEqual([]);
  }));
}

const PRODUCTION = 'https://exact.expo.dev';
const FETCH_ATTEMPTS = 5;

// Answers https://exact.expo.dev from the local build, so the script's host check runs as in production, and
// records each event the page posts and each request that leaves the two hosts.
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
  // Registered last, so it answers the event path before the route above.
  await page.route(`${PRODUCTION}/_event`, route => {
    seen.events.push(JSON.parse(route.request().postData()));
    return route.fulfill({ status: 204 });
  });
  return seen;
}

async function visitProduction(page, path) {
  await page.goto(PRODUCTION + path);
  await page.waitForSelector('#exact-root[data-boot-ms]');
}

const named = (seen, name) => seen.events.filter(e => e.name === name).map(e => e.params);

// The events arrive in this process as the page posts them.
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
  await page.getByTestId('card-startHere').click();
  await page.waitForURL(/\/docs\/start$/);
  await until(() => named(seen, 'page_view').length === 2);
  await page.getByTestId('helpful-yes').click();
  await until(() => named(seen, 'page_vote_up').length === 1);

  const [home, start] = named(seen, 'page_view');
  expect(home).toMatchObject({ page_location: `${PRODUCTION}/docs`, page_referrer: '' });
  expect(start).toEqual({ page_location: `${PRODUCTION}/docs/start`, page_title: expect.stringMatching(/^Start here/) });
  expect(named(seen, 'home_click')[0]).toEqual({ page_location: `${PRODUCTION}/docs`, page_title: expect.any(String), section: 'explore-the-docs', link_text: expect.stringContaining('Start here'), link_url: `${PRODUCTION}/docs/start` });
  expect(named(seen, 'page_vote_up')).toEqual([{ page_location: `${PRODUCTION}/docs/start`, page_title: start.page_title, event_category: 'Page vote', value: '/docs/start' }]);
  // One session for the page's life, no cookie, and no request to another host.
  expect(new Set(seen.events.map(e => e.session)).size).toBe(1);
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
      await page.waitForFunction(() => document.querySelector('script[src="/assets/analytics.js"]'));
      expect({ label, events: seen.events, posts }).toEqual({ label, events: [], posts: [] });
    });
  }
});
