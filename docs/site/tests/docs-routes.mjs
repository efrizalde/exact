import { expect, test } from 'bun:test';
import { ogSiteName, site } from '../constants/site.ts';

export function registerDocsRouteTests({ visit, withPage, visitWithTools, headingInView, headTags, headBecomes, getOrigin }) {
  test('known moved paths redirect to /docs/... with their redirect banner', () => withPage({}, async page => {
    for (const [from, to] of [
      ['/start-here', '/docs/start'],
      ['/start', '/docs/start'],
      ['/recipes/website', '/docs/start-site'],
    ]) {
      await visit(page, from);
      await page.getByTestId('redirected').waitFor();
      expect([from, new URL(page.url()).pathname]).toEqual([from, to]);
      expect(await page.getByTestId('redirected').innerText()).toContain(from);
    }
  }));

  test('WebMCP pageAt resolves old root paths via redirects and serves /docs as a home page', () => withPage({}, async page => {
    const call = await visitWithTools(page);
    const origin = getOrigin();
    expect((await call('get_page_markdown', { path: '/recipes/website', section: 'a deep link' })).value).toStartWith('# Recipe: a website\n## A deep link');
    expect((await call('get_page_markdown', { path: `${site.origin || origin}/recipes/website.md`, section: 'a deep link' })).value).toStartWith('# Recipe: a website\n## A deep link');
    expect((await call('get_page_markdown', { path: '/docs', section: '' })).value).toStartWith('# Exact Documentation');
    expect(JSON.parse((await call('get_page_info', { path: '/recipes/website' })).value)).toMatchObject({
      path: '/docs/recipes/website',
      title: 'Recipe: a website',
    });
    expect(JSON.parse((await call('get_page_info', { path: '/docs/' })).value)).toMatchObject({
      path: '/docs',
      title: 'Exact Documentation',
    });
    for (const [given, value, location] of [
      ['/docs', 'Opened /docs.', '/docs'],
      ['/start', 'Opened /docs/start.', '/docs/start'],
      ['/recipes/website#a-deep-link', 'Opened /docs/recipes/website.', '/docs/recipes/website#a-deep-link'],
      [`${site.origin || origin}/recipes/website.md#a-deep-link`, 'Opened /docs/recipes/website.', '/docs/recipes/website#a-deep-link'],
    ]) {
      expect([given, await call('navigate_page', { path: given })]).toMatchObject([given, { outcome: 'ok', value }]);
      await page.waitForURL(origin + location);
    }
    await headingInView(page);
  }));

  test('root renders a minimal Exact placeholder linking to /docs, and client-side navigation syncs head tags', () => withPage({}, async page => {
    const readHead = () => page.evaluate(() => {
      const canonical = document.querySelector('link[rel="canonical"]')?.getAttribute('href') ?? null;
      const markdown = document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') ?? null;
      const siteName = document.querySelector('meta[property="og:site_name"]')?.getAttribute('content') ?? null;
      const raw = document.querySelector('script[type="application/ld+json"]')?.textContent ?? '';
      const graph = raw ? JSON.parse(raw)['@graph'] ?? [] : [];
      const types = graph.map(node => node['@type']);
      const article = graph.find(node => node['@type'] === 'TechArticle');
      const breadcrumbs = graph.find(node => node['@type'] === 'BreadcrumbList')?.itemListElement?.map(item => item.item) ?? [];
      return { canonical, markdown, siteName, types, articleUrl: article?.url ?? null, breadcrumbs };
    });

    await visit(page, '/');
    await page.getByTestId('root-placeholder').waitFor();
    expect(await page.getByRole('heading', { level: 1, name: 'Exact', exact: true }).count()).toBe(1);
    expect(await page.getByTestId('sidebar-shown').count()).toBe(0);
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/`,
      markdown: `${site.origin}/index.md`,
      siteName: ogSiteName('/'),
      types: ['WebSite', 'Organization'],
      articleUrl: null,
      breadcrumbs: [],
    });

    await page.getByTestId('placeholder-docs-link').click();
    await page.waitForURL(url => new URL(url).pathname === '/docs');
    await page.getByTestId('home-page').waitFor();
    await page.waitForFunction(expected => document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') === expected, `${site.origin}/docs.md`);
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/docs`,
      markdown: `${site.origin}/docs.md`,
      siteName: ogSiteName('/docs'),
      types: ['WebSite', 'Organization'],
      articleUrl: null,
      breadcrumbs: [],
    });

    await page.getByTestId('card-startHere').click();
    await page.waitForURL('**/docs/start');
    await page.waitForFunction(expected => document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') === expected, `${site.origin}/docs/start.md`);
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/docs/start`,
      markdown: `${site.origin}/docs/start.md`,
      siteName: ogSiteName('/docs/start'),
      types: ['TechArticle', 'BreadcrumbList', 'WebSite', 'Organization'],
      articleUrl: `${site.origin}/docs/start`,
      breadcrumbs: [`${site.origin}/docs`, `${site.origin}/docs/start`],
    });

    await page.goBack();
    await page.waitForURL(url => new URL(url).pathname === '/docs');
    await page.waitForFunction(expected => document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') === expected, `${site.origin}/docs.md`);
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/docs`,
      markdown: `${site.origin}/docs.md`,
      siteName: ogSiteName('/docs'),
      types: ['WebSite', 'Organization'],
      articleUrl: null,
      breadcrumbs: [],
    });

    await page.goBack();
    await page.waitForURL(url => new URL(url).pathname === '/');
    await page.waitForFunction(expected => document.querySelector('link[rel="alternate"][type="text/markdown"]')?.getAttribute('href') === expected, `${site.origin}/index.md`);
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/`,
      markdown: `${site.origin}/index.md`,
      siteName: ogSiteName('/'),
      types: ['WebSite', 'Organization'],
      articleUrl: null,
      breadcrumbs: [],
    });
  }));

  test('navigating between / and /docs, even with a late page-head.js, matches direct-load head tags', () => withPage({}, async page => {
    await visit(page, '/docs');
    const docsHead = await headTags(page);
    await visit(page, '/');
    const rootHead = await headTags(page);
    await page.getByTestId('placeholder-docs-link').click();
    await page.waitForURL(url => new URL(url).pathname === '/docs');
    expect(await headBecomes(page, docsHead)).toEqual(docsHead);
    await page.goBack();
    await page.waitForURL(url => new URL(url).pathname === '/');
    expect(await headBecomes(page, rootHead)).toEqual(rootHead);

    let releaseScript;
    const held = new Promise(resolve => { releaseScript = resolve; });
    await page.route('**/assets/page-head.js', async route => {
      await held;
      await route.continue();
    }, { times: 1 });
    await page.goto(`${getOrigin()}/`, { waitUntil: 'domcontentloaded' });
    await page.getByTestId('placeholder-docs-link').click();
    await page.waitForURL(url => new URL(url).pathname === '/docs');
    await page.getByTestId('home-page').waitFor();
    releaseScript();
    expect(await headBecomes(page, docsHead)).toEqual(docsHead);
  }));
}
