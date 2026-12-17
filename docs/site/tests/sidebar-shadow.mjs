import { expect, test } from 'bun:test';

export function registerSidebarShadowTests({ visit, withPage }) {
  test('sidebar tabs keep a full-width divider with no box-shadow when the list under them scrolls', () => withPage({}, async page => {
    const read = () => page.evaluate(() => {
      const list = document.querySelector('[data-testid="sidebar-list"]');
      const sidebar = document.querySelector('[data-testid="sidebar-shown"]');
      const tabs = document.querySelector('[data-testid="tab-reference"]').parentElement;
      const sidebarBox = sidebar.getBoundingClientRect();
      const tabsBox = tabs.getBoundingClientRect();
      return {
        scrolled: list.scrollTop > 0,
        scrolledFlag: sidebar.dataset.sidebarScrolled === 'true',
        shadow: getComputedStyle(tabs).boxShadow !== 'none',
        fullWidth: Math.abs(tabsBox.left - sidebarBox.left) < 0.5 && Math.abs(tabsBox.right - sidebarBox.right) < 0.5,
      };
    });
    const until = (scrolled, scrolledFlag) => page.waitForFunction(([scrolled, scrolledFlag]) => {
      const list = document.querySelector('[data-testid="sidebar-list"]');
      const sidebar = document.querySelector('[data-testid="sidebar-shown"]');
      const tabs = document.querySelector('[data-testid="tab-reference"]').parentElement;
      return list.scrollTop > 0 === scrolled
        && (sidebar.dataset.sidebarScrolled === 'true') === scrolledFlag
        && getComputedStyle(tabs).boxShadow === 'none';
    }, [scrolled, scrolledFlag]);
    const scrollList = top => page.evaluate(top => { document.querySelector('[data-testid="sidebar-list"]').scrollTop = top; }, top);

    await visit(page, '/docs/exact2/start');
    expect(await read()).toEqual({ scrolled: false, scrolledFlag: false, shadow: false, fullWidth: true });
    await scrollList(120);
    await until(true, true);
    expect(await read()).toEqual({ scrolled: true, scrolledFlag: true, shadow: false, fullWidth: true });
    await scrollList(0);
    await until(false, false);

    await visit(page, '/docs/exact2/recipes/website');
    await until(true, true);
    expect(await read()).toEqual({ scrolled: true, scrolledFlag: true, shadow: false, fullWidth: true });
    await page.getByTestId('tab-learn').click();
    await page.waitForURL(url => url.pathname.startsWith('/docs/exact2/learn/'));
    await until(false, false);
  }));
}
