import { expect, test } from 'bun:test';

export function registerFragmentLinkTests({ visit, withPage, headingInView }) {
  test('bookmarks follow moved web sections and keep new Learn sections on their own page', () => withPage({}, async page => {
    for (const [from, section, to] of [
      ['data', 'offline-data-on-the-web', 'data-on-the-web'],
      ['interactions', 'declare-editor-shortcuts', 'browser-interactions'],
      ['data', 'save-a-small-value', 'data'],
      ['interactions', 'keyboard', 'interactions'],
    ]) {
      const suffix = `?via=bookmark#${section}`;
      await visit(page, `/docs/learn/${from}${suffix}`);
      const url = new URL(page.url());
      expect(url.pathname + url.search + url.hash).toBe(`/docs/learn/${to}${suffix}`);
      await headingInView(page, `h-${section}`);
    }
  }));

  test('a table-of-contents link scrolls the article to its heading and Back returns to the top', () => withPage({}, async page => {
    await visit(page, '/docs/start-site');
    const before = await page.getByTestId('h-routes-with-parameters').boundingBox();
    expect(before.y).toBeGreaterThan(900);
    const link = page.locator('[data-testid="toc"] a[href="/docs/start-site#routes-with-parameters"]');

    await link.click();
    await headingInView(page);
    expect(await page.evaluate(() => [location.hash, document.querySelector(':target')?.id ?? null])).toEqual(['#routes-with-parameters', 'routes-with-parameters']);

    await page.goBack();
    await page.waitForFunction(() => location.hash === '' && scrollY === 0);
  }));

  test('the On this page indicator tracks the active chapter on scroll and click', () => withPage({ colorScheme: 'dark' }, async page => {
    await visit(page, '/docs/start-site');
    await page.waitForFunction(() => {
      const bar = document.querySelector('[data-testid="toc-bar"]');
      return bar && Number(getComputedStyle(bar).opacity) > 0.9 && bar.getBoundingClientRect().height > 0;
    });

    const targetY = await page.evaluate(() => {
      const h = document.getElementById('routes-with-parameters');
      return Math.round(scrollY + h.getBoundingClientRect().top - 20);
    });
    await page.evaluate(y => window.scrollTo({ top: y, behavior: 'instant' }), targetY);
    await page.waitForFunction(() => {
      const bar = document.querySelector('[data-testid="toc-bar"]');
      const target = document.getElementById('toc-link-routes-with-parameters');
      return bar && target && target.dataset.testid === 'toc-active' && Math.abs(bar.getBoundingClientRect().top - target.getBoundingClientRect().top) < 2;
    });

    const lastLink = page.locator('#toc-list a').last();
    const lastId = await lastLink.getAttribute('id');
    await lastLink.click();
    await page.waitForFunction(id => {
      const bar = document.querySelector('[data-testid="toc-bar"]');
      const target = document.getElementById(id);
      return bar && target && target.dataset.testid === 'toc-active' && Math.abs(bar.getBoundingClientRect().top - target.getBoundingClientRect().top) < 2;
    }, lastId);
  }));

  test('a deep page resolves and follows its table-of-contents and permalink links with a query', () => withPage({}, async page => {
    const start = '/docs/exact2/reference/developer/sign-in-through-the-system-browser-openauthsession?utm=x';
    await visit(page, start);
    const toc = page.getByTestId('toc').getByRole('link', { name: 'Notifications', exact: true });
    const permalink = page.getByTestId('h-push').locator('..').getByRole('link', { name: 'Link to this section' });
    expect(await toc.getAttribute('href')).toBe(`${start}#notifications`);
    expect(await permalink.getAttribute('href')).toBe(`${start}#push`);
    await page.evaluate(() => { globalThis.sameDoc = true; });
    const inView = id => page.waitForFunction(testId => {
      const box = document.querySelector(`[data-testid="${testId}"]`).getBoundingClientRect();
      return box.top >= 0 && box.bottom <= innerHeight;
    }, id);
    await toc.click();
    await inView('h-notifications');
    expect(await page.evaluate(() => [globalThis.sameDoc, location.pathname + location.search + location.hash])).toEqual([true, `${start}#notifications`]);
    await permalink.click();
    await inView('h-push');
    expect(await page.evaluate(() => [globalThis.sameDoc, location.pathname + location.search + location.hash])).toEqual([true, `${start}#push`]);
    await page.goBack();
    await page.waitForFunction(() => location.hash === '#notifications');
    await page.goBack();
    await page.waitForFunction(() => location.hash === '');
    expect(await page.evaluate(() => [globalThis.sameDoc, location.pathname + location.search + location.hash])).toEqual([true, start]);
  }));
}
