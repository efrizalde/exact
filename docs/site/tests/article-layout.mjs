import { expect, test } from 'bun:test';
import { marked } from 'marked';

function recordClipboardWrites() {
  window.clipboardWrites = [];
  Object.defineProperty(navigator, 'clipboard', {
    configurable: true,
    value: { writeText: async text => { window.clipboardWrites.push(text); } },
  });
}

export function registerArticleLayoutTests({ visit, withPage }) {
  test('on a narrow screen the page actions sit as far below the title as above the summary', () => withPage({ viewport: { width: 390, height: 844 } }, async page => {
    for (const path of ['/docs/start', '/docs/reference/cli', '/docs/learn/contract-for-humans']) {
      await visit(page, path);
      const gaps = await page.evaluate(() => {
        const box = element => element.getBoundingClientRect();
        const title = document.querySelector('[data-testid="page"] h1');
        const actions = document.querySelector('[data-testid="page-actions"]');
        const summary = document.querySelector('[data-testid="page-summary"]');
        return {
          wrapped: box(actions).top >= box(title).bottom,
          above: Math.round(box(actions).top - box(title).bottom),
          below: Math.round(box(summary).top - box(actions).bottom),
        };
      });
      expect([path, gaps]).toEqual([path, { wrapped: true, above: 10, below: 10 }]);
    }
  }));

  test('the labels in the right rail start at the same x', () => withPage({}, async page => {
    await visit(page, '/docs/modules');
    const rail = await page.evaluate(() => {
      const textBox = element => { const range = document.createRange(); range.selectNodeContents(element); return range.getBoundingClientRect(); };
      const labels = [...document.querySelectorAll('nav[aria-label="Page"] *')].filter(element => !element.childElementCount && ['Is this helpful?', 'On this page'].includes(element.textContent));
      return labels.map(label => [label.textContent, textBox(label).width > 0 && textBox(label).height > 0, Math.round(textBox(label).left - textBox(labels[0]).left)]);
    });
    expect(rail).toEqual([['Is this helpful?', true, 0], ['On this page', true, 0]]);
  }));

  for (const [path, width] of [['/docs/exact2/reference/pitfalls/layout', 390], ['/docs/exact2/learn/contract-for-agents/completion-criteria', 320]]) test(`at ${width}px each breadcrumb separator stays on the line of the crumb before it on ${path}`, () => withPage({ viewport: { width, height: 844 } }, async page => {
    await visit(page, path);
    const trail = await page.evaluate(() => {
      const nav = document.querySelector('[data-testid="breadcrumbs"]');
      const middle = box => (box.top + box.bottom) / 2;
      const crumbs = [...nav.firstElementChild.children].filter(element => element.dataset.testid !== 'crumb-current');
      const homeIcon = nav.querySelector('svg, img').getBoundingClientRect();
      return {
        homeIconOpensHome: document.elementFromPoint(homeIcon.left + homeIcon.width / 2, homeIcon.top + homeIcon.height / 2).closest('a')?.getAttribute('href') === '/docs',
        wraps: nav.getBoundingClientRect().height > 40,
        overflows: nav.firstElementChild.scrollWidth > nav.firstElementChild.clientWidth,
        separators: crumbs.map(crumb => {
          const title = crumb.querySelector('[data-testid^="crumb-"]');
          const separator = crumb.lastElementChild.getBoundingClientRect();
          return [title.textContent, separator.width > 0 && Math.abs(middle([...title.getClientRects()].at(-1)) - middle(separator)) < 8];
        }),
      };
    });
    expect(trail).toEqual({ homeIconOpensHome: true, wraps: true, overflows: false, separators: trail.separators.map(([title]) => [title, true]) });
    expect(trail.separators.length).toBeGreaterThan(1);
  }));

  for (const [width, pairSideBySide] of [[1440, true], [390, false]]) test(`at ${width}px a lone Previous or Next card has the width and column it has in a pair`, () => withPage({ viewport: { width, height: 900 } }, async page => {
    const cards = async path => {
      await visit(page, path);
      return page.evaluate(() => {
        const pager = document.querySelector('[data-testid="pager"]');
        const pagerLeft = pager.getBoundingClientRect().left;
        return Object.fromEntries([...pager.querySelectorAll('[data-testid^="page-"]')].map(card => {
          const box = card.getBoundingClientRect();
          return [card.dataset.testid, { left: Math.round(box.left - pagerLeft), width: Math.round(box.width) }];
        }));
      });
    };
    const pair = await cards('/docs/start-site');
    expect(pair['page-next'].left > 0).toBe(pairSideBySide);
    expect([await cards('/docs/learn/contract-for-humans'), await cards('/docs/agents/contract-card')]).toEqual([{ 'page-next': pair['page-next'] }, { 'page-previous': pair['page-previous'] }]);
  }));

  test('every highlighted code token reaches 4.5:1 against its code block', async () => {
    for (const colorScheme of ['light', 'dark']) await withPage({ colorScheme }, async page => {
      for (const path of ['/docs/start', '/docs/exact2/reference/developer/generate-typescript-data-source-types']) {
        await visit(page, path, false);
        const lowest = await page.evaluate(() => {
          const rgb = value => value.match(/[\d.]+/g).slice(0, 3).map(Number);
          const luminance = ([r, g, b]) => [r, g, b].map(v => v / 255).map(v => v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4).reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
          const backdrop = element => {
            for (let node = element; node; node = node.parentElement) {
              const color = getComputedStyle(node).backgroundColor;
              if (!/rgba\(.*, 0\)$/.test(color) && color !== 'transparent') return color;
            }
            return 'rgb(255, 255, 255)';
          };
          let worst = [Infinity, ''];
          let measured = 0;
          for (const token of document.querySelectorAll('span[style*="light-dark("]')) {
            if (!token.textContent.trim()) continue;
            measured += 1;
            const [a, b] = [luminance(rgb(getComputedStyle(token).color)), luminance(rgb(backdrop(token)))].sort((x, y) => y - x);
            const ratio = (a + 0.05) / (b + 0.05);
            if (ratio < worst[0]) worst = [ratio, getComputedStyle(token).color];
          }
          return [...worst, measured];
        });
        expect([colorScheme, path, lowest[2] > 0, lowest[0] >= 4.5, /^rgb/.test(lowest[1])]).toEqual([colorScheme, path, true, true, true]);
      }
    });
  });

  for (const [lang, path, file] of [
    ['rust', '/docs/learn/two-finger-input', 'game/guide/TWO-FINGER.md'],
    ['contract', '/docs/start-site', 'web/AUTHORING.md'],
  ]) test(`Copy preserves the ${lang} source including blank lines`, () => withPage({}, async page => {
    const markdown = await Bun.file(new URL(`../../../${file}`, import.meta.url)).text();
    const source = marked.lexer(markdown).find(token => token.type === 'code' && token.lang === lang).text;
    expect(source).toContain('\n\n');

    await page.addInitScript(recordClipboardWrites);
    await visit(page, path);
    const block = page.getByTestId('code-block').filter({ has: page.getByText(lang, { exact: true }) }).first();
    await block.getByTestId('copy').click();
    await page.waitForFunction(() => window.clipboardWrites.length === 1);
    const copied = await page.evaluate(() => window.clipboardWrites[0]);
    expect(Buffer.from(copied)).toEqual(Buffer.from(source));
  }));

  test('setup and article tabs preserve keyboard focus, wire tabpanel ARIA, and copy runnable commands', () => withPage({}, async page => {
    await page.addInitScript(recordClipboardWrites);
    await visit(page, '/docs');
    const cliTab = page.getByTestId('setup-tab-cli');
    await cliTab.focus();
    await page.keyboard.press('Enter');
    const afterCli = await page.evaluate(() => {
      const tab = document.querySelector('[data-testid="setup-tab-cli"]');
      const panel = document.querySelector('[data-testid="setup-cli-panel"]');
      return {
        tablistBackground: getComputedStyle(tab.parentElement).backgroundColor,
        focused: document.activeElement === tab,
        selected: tab.getAttribute('aria-selected'),
        panelRole: panel?.getAttribute('role'),
        labelledByMatches: panel?.getAttribute('aria-labelledby') === tab.id,
        panelVisible: panel ? getComputedStyle(panel).display !== 'none' : false,
      };
    });
    expect(afterCli).toEqual({
      tablistBackground: 'rgba(0, 0, 0, 0)',
      focused: true,
      selected: 'true',
      panelRole: 'tabpanel',
      labelledByMatches: true,
      panelVisible: true,
    });

    await page.getByTestId('setup').getByTestId('copy').click();
    await page.waitForFunction(() => window.clipboardWrites.length === 1);
    const cliCopied = await page.evaluate(() => window.clipboardWrites[0]);
    const cliLines = cliCopied.split('\n');
    expect(cliLines[0]).toContain('cd exact');
    expect(cliLines[1]).toContain('--static-web build apps/hello');
    expect(cliLines[2]).toBe('target/debug/exact help');

    await cliTab.focus();
    await page.keyboard.press('ArrowRight');
    const afterArrow = await page.evaluate(() => ({
      activeTestId: document.activeElement?.dataset?.testid,
      selected: document.querySelector('[data-testid="setup-tab-platforms"]')?.getAttribute('aria-selected'),
      panelVisible: getComputedStyle(document.querySelector('[data-testid="setup-platforms-panel"]')).display !== 'none',
    }));
    expect(afterArrow).toEqual({ activeTestId: 'setup-tab-platforms', selected: 'true', panelVisible: true });

    await page.getByTestId('setup').getByTestId('copy').click();
    await page.waitForFunction(() => window.clipboardWrites.length === 2);
    const platformsCopied = await page.evaluate(() => window.clipboardWrites[1]);
    expect(platformsCopied).toContain('target/debug/exact help build');
    expect(platformsCopied).toContain('apps/web-fixture/counter');
    expect(platformsCopied).toContain('bun web/serve/serve.mjs --publication target/site/counter');

    await visit(page, '/docs/exact2/modules');
    const secondTab = page.getByTestId('tab-tabs-0-1');
    await secondTab.focus();
    await page.keyboard.press('Enter');
    const articleTab = await page.evaluate(() => {
      const tab = document.querySelector('[data-testid="tab-tabs-0-1"]');
      return { focused: document.activeElement === tab, selected: tab.getAttribute('aria-selected') };
    });
    expect(articleTab).toEqual({ focused: true, selected: 'true' });

    await visit(page, '/docs/agents');
    const promptCopy = page.getByTestId('agent-prompt-copy');
    await promptCopy.focus();
    await page.evaluate(() => { window.promptCopyEl = document.querySelector('[data-testid="agent-prompt-copy"]'); });
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => document.querySelector('[data-testid="agent-prompt-copy"]')?.textContent.trim() === 'Copied');
    const copiedState = await page.evaluate(() => {
      const btn = document.querySelector('[data-testid="agent-prompt-copy"]');
      return { sameNode: btn === window.promptCopyEl, focused: document.activeElement === btn };
    });
    expect(copiedState).toEqual({ sameNode: true, focused: true });
    await page.waitForFunction(() => document.querySelector('[data-testid="agent-prompt-copy"]')?.textContent.trim() === 'Copy prompt', null, { timeout: 4000 });
    const resetState = await page.evaluate(() => {
      const btn = document.querySelector('[data-testid="agent-prompt-copy"]');
      return { sameNode: btn === window.promptCopyEl, focused: document.activeElement === btn };
    });
    expect(resetState).toEqual({ sameNode: true, focused: true });
  }));

  test('prerendered home illustrations respect prefers-reduced-motion without JavaScript', () => withPage({ reducedMotion: 'reduce', javaScriptEnabled: false }, async page => {
    await visit(page, '/docs', false);
    const animated = await page.evaluate(() =>
      [...document.querySelectorAll('[data-testid="hero-grid"] *, [data-testid="principles"] svg *')]
        .map(el => getComputedStyle(el).animationName)
        .filter(name => name && name !== 'none'),
    );
    expect(animated).toEqual([]);
  }));

  test('ordered-list markers meet WCAG AA 4.5:1 contrast in light and dark', async () => {
    for (const colorScheme of ['light', 'dark']) await withPage({ colorScheme }, async page => {
      await visit(page, '/docs/learn/games');
      const ratio = await page.evaluate(() => {
        const channel = v => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
        const lum = css => { const [r, g, b] = css.match(/[\d.]+/g).map(Number); return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b); };
        const backdrop = el => {
          for (let n = el; n; n = n.parentElement) {
            const bg = getComputedStyle(n).backgroundColor;
            if (bg !== 'transparent' && !/^rgba\(.*,\s*0\)$/.test(bg)) return bg;
          }
          return 'rgb(255, 255, 255)';
        };
        const marker = [...document.querySelectorAll('[data-testid="page"] *')].find(el => !el.childElementCount && el.textContent.trim() === '1.');
        if (!marker) return 0;
        const [high, low] = [lum(getComputedStyle(marker).color), lum(backdrop(marker))].sort((a, b) => b - a);
        return Math.round(((high + 0.05) / (low + 0.05)) * 100) / 100;
      });
      expect([colorScheme, ratio >= 4.5]).toEqual([colorScheme, true]);
    });
  });

  test('long inline code wraps on mobile without collapsing table columns', async () => {
    await withPage({ viewport: { width: 390, height: 844 } }, async page => {
      for (const [path, wrappedNeedle] of [
        ['/docs/reference/game-input', '{"type":"inputBlocked"'],
        ['/docs/learn/games-3d', 'Shadows::new().quality(ShadowQuality::High)'],
      ]) {
        await visit(page, path);
        const result = await page.evaluate(needle => {
          const code = [...document.querySelectorAll('.ex-ic')].find(el => el.textContent.includes(needle));
          return {
            overflow: Math.max(0, document.documentElement.scrollWidth - document.documentElement.clientWidth),
            lines: code ? code.getClientRects().length : 0,
          };
        }, wrappedNeedle);
        expect([path, result.overflow, result.lines > 1]).toEqual([path, 0, true]);
      }

      await visit(page, '/docs/modules');
      const mobileTable = await page.evaluate(() => {
        const code = [...document.querySelectorAll('table.ex-table .ex-ic')].find(el => el.textContent === 'ExactModuleContext');
        return {
          overflow: Math.max(0, document.documentElement.scrollWidth - document.documentElement.clientWidth),
          lines: code ? code.getClientRects().length : 0,
          cellWidth: Math.round(code?.closest('td')?.getBoundingClientRect().width ?? 0),
        };
      });
      expect([mobileTable.overflow, mobileTable.lines, mobileTable.cellWidth >= 180]).toEqual([0, 1, true]);
    });

    await withPage({ viewport: { width: 1440, height: 900 } }, async page => {
      await visit(page, '/docs/exact2/reference/contract-grammar/events');
      const desktopTable = await page.evaluate(() => {
        const code = [...document.querySelectorAll('table.ex-table .ex-ic')].find(el => el.textContent === 'IntersectionObserverEntry');
        return {
          lines: code ? code.getClientRects().length : 0,
          cellWidth: Math.round(code?.closest('td')?.getBoundingClientRect().width ?? 0),
        };
      });
      expect([desktopTable.lines, desktopTable.cellWidth >= 200]).toEqual([1, true]);
    });
  });
}
