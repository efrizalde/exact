import { expect, test } from 'bun:test';

export function registerBottomDividerTests({ visit, withPage }) {
  test('the dividers at the bottom of a page sit centered between what is above and below them', async () => {
    const gaps = page => page.evaluate(() => {
      const box = element => element.getBoundingClientRect();
      const round = px => Math.round(px * 10) / 10;
      const rule = document.querySelector('[data-testid="pager-rule"]');
      let above = rule.previousElementSibling;
      while (box(above).height === 0) above = above.previousElementSibling;
      const footer = document.querySelector('[data-testid="footer"]');
      const lastAboveFooter = document.querySelector('[data-testid="updated"]') ?? rule.nextElementSibling;
      const footerLineBottom = box(footer).top + parseFloat(getComputedStyle(footer).borderTopWidth);
      const footerContentTop = Math.min(...[...footer.children].map(child => box(child).top));
      return {
        pager: [round(box(rule).top - box(above).bottom), round(box(rule.nextElementSibling).top - box(rule).bottom)],
        footer: [round(box(footer).top - box(lastAboveFooter).bottom), round(footerContentTop - footerLineBottom)],
      };
    });
    const centered = { pager: [36, 36], footer: [36, 36] };

    for (const viewport of [{ width: 1440, height: 900 }, { width: 390, height: 844 }]) {
      await withPage({ viewport }, async page => {
        for (const path of ['/docs/reference/contract-grammar', '/docs/learn/contract-for-humans', '/docs/recipes/floating-window']) {
          await visit(page, path);
          expect([viewport.width, path, await gaps(page)]).toEqual([viewport.width, path, centered]);
        }
      });
    }
  });
}
