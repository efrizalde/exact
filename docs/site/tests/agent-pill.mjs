import { expect, test } from 'bun:test';

export function registerAgentPillTests({ visit, withPage }) {
  test('the home page agent pill is a single button with distinct hover, pressed and copied states in light and dark', async () => {
    for (const colorScheme of ['light', 'dark']) await withPage({ colorScheme }, async page => {
      await page.addInitScript(() => {
        window.clipboardWrites = [];
        Object.defineProperty(navigator, 'clipboard', {
          configurable: true,
          value: { writeText: text => { window.clipboardWrites.push(text); return Promise.resolve(); } },
        });
      });
      await visit(page, '/docs');
      const pill = page.getByTestId('agent-pill');
      const read = () => pill.evaluate(el => {
        const cs = getComputedStyle(el);
        return {
          tag: el.tagName,
          nestedButtons: el.querySelectorAll('button').length,
          cursor: cs.cursor,
          bg: cs.backgroundColor,
          border: cs.borderColor,
          color: cs.color,
          opacity: cs.opacity,
          scale: cs.scale,
          pressed: el.hasAttribute('data-pressed'),
          ariaLabel: el.getAttribute('aria-label'),
          title: el.getAttribute('title'),
        };
      });

      await page.mouse.move(10, 10);
      const rest = await read();
      expect([colorScheme, rest.tag, rest.nestedButtons, rest.cursor, rest.opacity, rest.title]).toEqual([
        colorScheme, 'BUTTON', 0, 'pointer', '1', 'Copy prompt',
      ]);
      expect(rest.ariaLabel).toContain('Teach your agent how to use Exact: docs/start-here.md');

      const box = await pill.boundingBox();
      await page.mouse.move(box.x + box.width * 0.4, box.y + box.height * 0.5);
      await page.waitForFunction(base => {
        const cs = getComputedStyle(document.querySelector('[data-testid="agent-pill"]'));
        return cs.backgroundColor !== base.bg && cs.borderColor !== base.border && cs.color !== base.color;
      }, rest);
      const hover = await read();
      expect([colorScheme, hover.opacity, hover.pressed]).toEqual([colorScheme, '1', false]);

      await page.mouse.down();
      await page.waitForFunction(prev => {
        const el = document.querySelector('[data-testid="agent-pill"]');
        const cs = getComputedStyle(el);
        return el.hasAttribute('data-pressed') && cs.backgroundColor !== prev.bg && parseFloat(cs.scale) < 1;
      }, hover);
      const pressed = await read();
      expect([colorScheme, pressed.opacity, pressed.bg !== rest.bg, pressed.bg !== hover.bg]).toEqual([
        colorScheme, '1', true, true,
      ]);

      await page.mouse.up();
      await page.waitForFunction(() => window.clipboardWrites.length === 1);
      const copied = await read();
      expect([colorScheme, copied.title, copied.ariaLabel?.endsWith('Copied')]).toEqual([colorScheme, 'Copied', true]);

      await page.mouse.move(10, 10);
      await pill.focus();
      await page.keyboard.press('Shift+Tab');
      await page.keyboard.press('Tab');
      const focused = await pill.evaluate(el => {
        const cs = getComputedStyle(el);
        return document.activeElement === el && el.matches(':focus-visible') && cs.outlineStyle !== 'none' && parseFloat(cs.outlineWidth) > 0;
      });
      expect([colorScheme, focused]).toEqual([colorScheme, true]);

      await page.keyboard.down('Space');
      await page.waitForFunction(base => {
        const el = document.querySelector('[data-testid="agent-pill"]');
        const cs = getComputedStyle(el);
        return el.hasAttribute('data-pressed') && cs.backgroundColor !== base.bg && parseFloat(cs.scale) < 1;
      }, rest);
      await page.keyboard.up('Space');
      await page.waitForFunction(() => window.clipboardWrites.length === 2);
    });
  });

  test('the home page agent pill keeps docs/start-here.md wholly visible across viewports without overflow', async () => {
    for (const [width, height, radius] of [
      [1440, 900, '9999px'],
      [840, 900, '9999px'],
      [640, 844, '9999px'],
      [560, 844, '9999px'],
      [430, 932, '9999px'],
      [390, 844, '9999px'],
      [320, 568, '9999px'],
    ]) await withPage({ viewport: { width, height } }, async page => {
      await visit(page, '/docs');
      const layout = await page.evaluate(() => {
        const pill = document.querySelector('[data-testid="agent-pill"]');
        const path = document.querySelector('[data-testid="agent-pill-path"]');
        const main = document.querySelector('[data-testid="page"]');
        const rect = pill.getBoundingClientRect();
        const mainRect = main.getBoundingClientRect();
        const range = document.createRange();
        range.selectNodeContents(path);
        const pathRect = range.getBoundingClientRect();
        const kids = [...pill.children].map(c => c.getBoundingClientRect());
        const bodyStyle = getComputedStyle(pill.children[1]);
        return {
          overflowX: document.documentElement.scrollWidth > window.innerWidth,
          radius: getComputedStyle(pill).borderRadius,
          pathText: path.textContent,
          pathVisible: pathRect.width > 0 && pathRect.height > 0 &&
            pathRect.left >= rect.left - 0.5 && pathRect.right <= rect.right + 0.5 &&
            pathRect.top >= rect.top - 0.5 && pathRect.bottom <= rect.bottom + 0.5,
          unclipped: bodyStyle.overflow === 'visible' && bodyStyle.maskImage === 'none',
          withinMain: rect.left >= mainRect.left - 0.5 && rect.right <= mainRect.right + 0.5,
          kidsWithinPill: kids.every(k => k.left >= rect.left - 0.5 && k.right <= rect.right + 0.5 && k.top >= rect.top - 0.5 && k.bottom <= rect.bottom + 0.5),
        };
      });
      expect([width, layout.overflowX, layout.radius, layout.pathText, layout.pathVisible, layout.unclipped, layout.withinMain, layout.kidsWithinPill]).toEqual([
        width, false, radius, 'docs/start-here.md', true, true, true, true,
      ]);
    });
  });
}
