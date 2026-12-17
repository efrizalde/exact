import { expect, test } from 'bun:test';

export function registerSidebarShadowTests({ visit, withPage }) {
  test('the shadow under the sidebar tabs shows only while the list under them is scrolled', () => withPage({}, async page => {
    const read = () => page.evaluate(() => ({
      scrolled: document.querySelector('[data-testid="sidebar-list"]').scrollTop > 0,
      shadow: getComputedStyle(document.querySelector('[data-testid="tab-reference"]').parentElement).boxShadow !== 'none',
    }));
    const until = (scrolled, shadow) => page.waitForFunction(([scrolled, shadow]) =>
      document.querySelector('[data-testid="sidebar-list"]').scrollTop > 0 === scrolled
      && getComputedStyle(document.querySelector('[data-testid="tab-reference"]').parentElement).boxShadow !== 'none' === shadow, [scrolled, shadow]);
    const scrollList = top => page.evaluate(top => { document.querySelector('[data-testid="sidebar-list"]').scrollTop = top; }, top);

    await visit(page, '/docs/exact2/start');
    expect(await read()).toEqual({ scrolled: false, shadow: false });
    await scrollList(120);
    await until(true, true);
    await scrollList(0);
    await until(false, false);

    await visit(page, '/docs/exact2/recipes/website');
    await until(true, true);
    await page.getByTestId('tab-learn').click();
    await page.waitForURL(url => url.pathname.startsWith('/docs/exact2/learn/'));
    await until(false, false);
  }));
}
