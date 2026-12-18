import { expect, test } from 'bun:test';
import { archivedVersions, CURRENT_DOCS_VERSION } from '../constants/versions.ts';
import { defaultVersionLabel } from '../tools/snapshot-version.ts';

export function registerVersioningTests({ visit, withPage }) {
  test('/docs/latest and /docs/latest/* redirect cleanly to /docs and /docs/*', () => withPage({}, async page => {
    await visit(page, '/docs/latest');
    await page.waitForURL(url => new URL(url).pathname === '/docs');
    expect(new URL(page.url()).pathname).toBe('/docs');

    await visit(page, '/docs/latest/start-site');
    await page.waitForURL('**/docs/start-site');
    expect(new URL(page.url()).pathname).toBe('/docs/start-site');

    await visit(page, '/docs/latest/start-site?ref=alias#a-deep-link');
    await page.waitForURL(url => new URL(url).pathname === '/docs/start-site');
    const { pathname, search, hash } = new URL(page.url());
    expect([pathname, search, hash]).toEqual(['/docs/start-site', '?ref=alias', '#a-deep-link']);

    await visit(page, '/docs/latest/start-site/#a-deep-link');
    await page.waitForURL(url => new URL(url).pathname === '/docs/start-site');
    expect(new URL(page.url()).hash).toBe('#a-deep-link');
  }));

  if (archivedVersions.length === 0) {
    test('version switcher and archived banner stay hidden when no archived versions are registered', () => withPage({}, async page => {
      await visit(page, '/docs/start');
      expect(await page.getByTestId('version-switcher').count()).toBe(0);
      expect(await page.getByTestId('archived-banner').count()).toBe(0);
    }));

    test('mobile menu hides the version switcher when no archived versions are registered', () => withPage({ viewport: { width: 390, height: 844 } }, async page => {
      await visit(page, '/docs/start');
      await page.getByTestId('menu').click();
      await page.getByTestId('site-menu').waitFor();
      expect(await page.getByTestId('menu-version-switcher').count()).toBe(0);
    }));
    return;
  }

  for (const archived of archivedVersions) registerArchiveTests(archived, visit, withPage);
}

function registerArchiveTests(archived, visit, withPage) {
  const latest = defaultVersionLabel(CURRENT_DOCS_VERSION);
  const archivedPrefix = `/docs/${archived.id}`;

  test(`${archived.label} version switcher swaps sidebar, preserves matching slugs, falls back to /start, and renders archived banner`, () => withPage({}, async page => {
    await visit(page, '/docs/start-site');
    const switcher = page.getByTestId('version-switcher');
    await switcher.waitFor();
    expect(await switcher.innerText()).toContain(latest);
    expect(await switcher.getAttribute('aria-label')).toBe(`${latest}, switch documentation version`);
    expect(await page.getByTestId('archived-banner').count()).toBe(0);
    expect(await page.evaluate(() => document.querySelector('meta[name="robots"]')?.getAttribute('content') ?? null)).toBeNull();

    await switcher.click();
    await page.getByTestId('version-menu').waitFor();
    expect(await page.getByTestId(`version-option-${archived.id}`).innerText()).toContain(`${archived.label} (archived)`);
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => !document.getElementById('version-menu')?.matches(':popover-open'));

    await switcher.click();
    await page.getByTestId(`version-option-${archived.id}`).click();
    await page.waitForURL(`**${archivedPrefix}/start-site`);

    const banner = page.getByTestId('archived-banner');
    await banner.waitFor();
    expect(await banner.getAttribute('data-markdown-ignore')).toBe('true');
    expect(await banner.innerText()).toContain(`You are viewing archived ${archived.label} docs.`);
    expect(await page.getByTestId('archived-switch-latest').innerText()).toBe(`Switch to ${latest}`);
    expect(await switcher.innerText()).toContain(`${archived.label} (archived)`);

    const sidebarHrefs = await page.locator('[data-testid="sidebar"] a[href]').evaluateAll(links => links.map(a => a.getAttribute('href')));
    expect(sidebarHrefs.length).toBeGreaterThan(0);
    expect(sidebarHrefs.every(href => href.startsWith(`${archivedPrefix}/`))).toBe(true);

    await page.waitForFunction(() => document.querySelector('meta[name="robots"]')?.getAttribute('content') === 'noindex, follow');

    await page.getByTestId('archived-switch-latest').click();
    await page.waitForURL('**/docs/start-site');
    await page.waitForFunction(() => document.querySelector('[data-testid="archived-banner"]') === null);
    await page.waitForFunction(() => document.querySelector('meta[name="robots"]') === null);

    await visit(page, '/docs/agents');
    await page.getByTestId('version-switcher').click();
    await page.getByTestId(`version-option-${archived.id}`).click();
    await page.waitForURL(`**${archivedPrefix}/start`);
    await page.getByTestId('archived-banner').waitFor();
  }));

  test(`direct load of archived ${archived.label} page sets noindex robots meta and mobile menu switches versions`, () => withPage({ viewport: { width: 390, height: 844 } }, async page => {
    await visit(page, `${archivedPrefix}/start`);
    await page.getByTestId('archived-banner').waitFor();
    expect(await page.evaluate(() => document.querySelector('meta[name="robots"]')?.getAttribute('content'))).toBe('noindex, follow');

    await page.getByTestId('menu').click();
    await page.getByTestId('site-menu').waitFor();
    await page.getByTestId('menu-version-switcher').click();
    await page.getByTestId('menu-version-option-latest').click();
    await page.waitForURL('**/docs/start');
    await page.waitForFunction(() => document.querySelector('meta[name="robots"]') === null);
  }));
}
