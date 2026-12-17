import { expect, test } from 'bun:test';
import { suiteBrowser } from '../../../tools/browser/launch.mjs';

const classicScrollbars = { args: ['--disable-features=OverlayScrollbar'], ignoreDefaultArgs: ['--hide-scrollbars'] };

export function registerScrollbarLayoutTests({ visit, pollUntil }) {
  test('the sidebar list ends its items where the tabs end while its scrollbar takes space', async () => {
    const chrome = await suiteBrowser('chromium', classicScrollbars);
    try {
      const page = await chrome.newPage({ viewport: { width: 1440, height: 900 } });
      for (const path of ['/docs/exact2/recipes/website', '/docs/exact2/reference/developer/installation-page']) {
        await visit(page, path);
        await page.waitForFunction(() => {
          const list = document.querySelector('[data-testid="sidebar-list"]');
          const current = list?.querySelector('[aria-current="page"]');
          if (!current) return false;
          const middle = box => (box.top + box.bottom) / 2;
          const offset = middle(current.getBoundingClientRect()) - middle(list.getBoundingClientRect());
          const revealed = Math.abs(offset) < 2;
          const clampedAtTop = offset < 0 && list.scrollTop === 0;
          const clampedAtBottom = offset > 0 && list.scrollTop >= list.scrollHeight - list.clientHeight - 1;
          return revealed || clampedAtTop || clampedAtBottom;
        });
        const edges = await page.evaluate(() => {
          const list = document.querySelector('[data-testid="sidebar-list"]');
          const right = element => Math.round(element.getBoundingClientRect().right * 10) / 10;
          return {
            scrollbar: list.offsetWidth - list.clientWidth,
            item: right(list.querySelector('[aria-current="page"]')),
            tabs: right(document.querySelector('[data-testid="tab-reference"]')),
            scrollLeft: list.scrollLeft,
          };
        });
        expect([path, edges.scrollbar > 0]).toEqual([path, true]);
        expect([path, edges.item, edges.scrollLeft]).toEqual([path, edges.tabs, 0]);
      }
    } finally {
      await chrome.close();
    }
  });

  test('the setup header shows tabs without a scrollbar above 640px, and a dropdown that fits its labels at 640px and below', async () => {
    const chrome = await suiteBrowser('chromium', classicScrollbars);
    try {
      const page = await chrome.newPage();
      for (const width of [1440, 641]) {
        await page.setViewportSize({ width, height: 900 });
        await visit(page, '/docs');
        const strip = await page.evaluate(() => {
          const tablist = document.querySelector('[data-testid="setup"] [role="tablist"]');
          const bottom = element => element.getBoundingClientRect().bottom;
          const active = tablist.querySelector('[aria-selected="true"]');
          return {
            dropdown: document.querySelector('[data-testid="setup-select"]').checkVisibility(),
            bars: [tablist.offsetWidth - tablist.clientWidth, tablist.offsetHeight - tablist.clientHeight],
            overflows: [tablist.scrollWidth > tablist.clientWidth, tablist.scrollHeight > tablist.clientHeight],
            underlineClipped: bottom(active) - bottom(tablist) >= 0.5,
            underlineOffHairline: Math.abs(bottom(active) - bottom(tablist.parentElement)) >= 0.5,
          };
        });
        expect([width, strip]).toEqual([width, {
          dropdown: false,
          bars: [0, 0],
          overflows: [false, false],
          underlineClipped: false,
          underlineOffHairline: false,
        }]);
      }
      for (const [width, expectMarkdownLabel] of [[640, true], [375, true], [374, false], [320, false]]) {
        await page.setViewportSize({ width, height: 900 });
        await visit(page, '/docs');
        const picker = await page.evaluate(() => {
          const select = document.querySelector('[data-testid="setup-select"]');
          const style = getComputedStyle(select);
          const box = select.getBoundingClientRect();
          const context = document.createElement('canvas').getContext('2d');
          context.font = `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
          const room = box.width - parseFloat(style.borderLeftWidth) - parseFloat(style.borderRightWidth) - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
          const overlaidIcon = [...document.querySelectorAll('[data-testid="setup"] svg, [data-testid="setup"] img')].some(icon => {
            const iconBox = icon.getBoundingClientRect();
            return icon.checkVisibility() && iconBox.right > box.left && iconBox.left < box.right && iconBox.bottom > box.top && iconBox.top < box.bottom;
          });
          const markdown = document.querySelector('[data-testid="setup-markdown"]');
          const markdownText = document.querySelector('[data-testid="setup-markdown-label"]');
          const visibleOptions = [...select.options].filter(option => !option.hidden);
          return {
            tabs: document.querySelector('[data-testid="setup"] [role="tablist"]').checkVisibility(),
            options: visibleOptions.map(option => option.text),
            labelsFit: visibleOptions.every(option => context.measureText(option.text).width <= room),
            overlaidIcon,
            markdownLink: markdown.checkVisibility(),
            markdownLabel: markdownText.checkVisibility(),
          };
        });
        expect([width, picker]).toEqual([width, {
          tabs: false,
          options: ['Agent prompt', 'CLI', 'Counter example'],
          labelsFit: true,
          overlaidIcon: false,
          markdownLink: true,
          markdownLabel: expectMarkdownLabel,
        }]);
      }
      await page.selectOption('[data-testid="setup-select"]', 'platforms');
      await page.waitForFunction(() => document.querySelector('[data-testid="setup-tab-platforms"]').getAttribute('aria-selected') === 'true'
        && document.querySelector('[data-testid="setup-platforms-panel"]').checkVisibility()
        && !document.querySelector('[id^="setup-panel-prompt"]').checkVisibility());
      await page.setViewportSize({ width: 641, height: 900 });
      await page.waitForFunction(() => document.querySelector('[data-testid="setup"] [role="tablist"]').checkVisibility()
        && !document.querySelector('[data-testid="setup-select"]').checkVisibility()
        && document.querySelector('[data-testid="setup-tab-platforms"]').getAttribute('aria-selected') === 'true'
        && document.querySelector('[data-testid="setup-platforms-panel"]').checkVisibility()
        && !document.querySelector('[id^="setup-panel-prompt"]').checkVisibility());
      await page.click('[data-testid="setup-tab-cli"]');
      await page.waitForFunction(() => document.querySelector('[data-testid="setup-tab-cli"]').getAttribute('aria-selected') === 'true'
        && document.querySelector('[data-testid="setup-cli-panel"]').checkVisibility()
        && !document.querySelector('[data-testid="setup-platforms-panel"]').checkVisibility());
      await page.setViewportSize({ width: 640, height: 900 });
      await page.waitForFunction(() => document.querySelector('[data-testid="setup-select"]').checkVisibility()
        && !document.querySelector('[data-testid="setup"] [role="tablist"]').checkVisibility()
        && document.querySelector('[data-testid="setup-select"]').value === 'cli'
        && document.querySelector('[data-testid="setup-cli-panel"]').checkVisibility()
        && !document.querySelector('[data-testid="setup-platforms-panel"]').checkVisibility());
    } finally {
      await chrome.close();
    }
  });

  test('a page keeps its frame and text in place whether it scrolls and while a dialog locks its scroll', async () => {
    const chrome = await suiteBrowser('chromium', classicScrollbars);
    try {
      const page = await chrome.newPage({ viewport: { width: 1440, height: 1080 } });
      const edges = () => page.evaluate(() => ({
        scrolls: document.documentElement.scrollHeight > document.documentElement.clientHeight,
        gutter: innerWidth - document.documentElement.getBoundingClientRect().right,
        frame: document.querySelector('[data-testid="page-frame"]').getBoundingClientRect().right,
        title: document.querySelector('h1').getBoundingClientRect().left,
      }));
      await visit(page, '/docs/exact2/reference/contract-grammar');
      const short = await edges();
      await visit(page, '/docs/reference/cli');
      const long = await edges();
      expect([short.scrolls, long.scrolls, short.gutter > 0]).toEqual([false, true, true]);
      expect([long.gutter, long.frame, long.title]).toEqual([short.gutter, short.frame, short.title]);
      await page.click('[data-testid="search-open"]');
      await page.waitForFunction(() => document.getElementById('search').open);
      expect(await edges()).toEqual(long);
      await page.keyboard.press('Escape');
      await page.waitForFunction(() => !document.getElementById('search').open);
      expect(await edges()).toEqual(long);
    } finally {
      await chrome.close();
    }
  });

  test('each breakpoint shows and enables the same chrome where a reserved gutter narrows 100vw', async () => {
    const chrome = await suiteBrowser('chromium', classicScrollbars);
    try {
      for (const width of [840, 1280]) {
        const context = await chrome.newContext({ viewport: { width, height: 900 } });
        await context.route('**/docs/reference/cli', async route => {
          const response = await route.fetch();
          await route.fulfill({ response, body: (await response.text()).replaceAll('::-webkit-scrollbar', '.unstyled::-webkit-scrollbar') });
        });
        const page = await context.newPage();
        await visit(page, '/docs/reference/cli');
        const read = () => page.evaluate(() => {
          const units = document.createElement('div');
          units.style.width = '100vw';
          document.body.append(units);
          const narrowed = units.getBoundingClientRect().width < innerWidth;
          units.remove();
          const shown = selector => document.querySelector(selector).checkVisibility();
          return {
            narrowed,
            header: shown('header'),
            sidebar: shown('[data-testid="sidebar-shown"]'),
            toc: shown('[data-testid="toc"]'),
          };
        });
        const expected = { narrowed: true, header: false, sidebar: true, toc: width >= 1280 };
        const parts = await pollUntil(read, actual => actual.header === expected.header && actual.sidebar === expected.sidebar && actual.toc === expected.toc, { bound: 3000 });
        expect([width, parts]).toEqual([width, expected]);
        await context.close();
      }
    } finally {
      await chrome.close();
    }
  });
}
