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

  test('reference bookmarks open the entry in its group and keep the query', () => withPage({}, async page => {
    for (const [guide, anchor, group] of [
      ['cli', 'check', '/check-format-and-fix'],
      ['cli', 'studio-edit', '/studio-scenarios'],
      ['diagnostics', 'sessionno-target', '/sessions'],
      ['compiler-diagnostics', 'type-unknown-name', '/types'],
      ['cli', 'build-for-the-web', ''],
    ]) {
      const path = `/docs/reference/${guide}`;
      const suffix = `?source=bookmark#${anchor}`;
      await visit(page, path + suffix);
      const { pathname, search, hash } = new URL(page.url());
      expect(pathname + search + hash).toBe(path + group + suffix);
      await headingInView(page, `h-${anchor}`);
    }
  }));

  test('the migration guide links directly to the command and its place in the contents', () => withPage({}, async page => {
    await visit(page, '/docs/migrate');
    const link = page.getByTestId('article-body').getByRole('link', { name: 'CLI reference' });
    const href = '/docs/reference/cli/set-up-and-develop#migrate';
    expect(await link.getAttribute('href')).toBe(href);
    await link.click();
    await headingInView(page, 'h-migrate');
    expect(await page.locator('#toc-list a').allTextContents()).toEqual(['setup', 'update', 'dev', 'module', 'migrate']);
  }));

  test('WebMCP pageAt resolves old root paths via redirects and serves /docs as a home page', () => withPage({}, async page => {
    const call = await visitWithTools(page);
    const origin = getOrigin();
    expect((await call('get_page_markdown', { path: '/recipes/website', section: 'routes with parameters' })).value).toStartWith('# Build a website\n## Routes with parameters');
    expect((await call('get_page_markdown', { path: `${site.origin || origin}/recipes/website.md`, section: 'routes with parameters' })).value).toStartWith('# Build a website\n## Routes with parameters');
    expect((await call('get_page_markdown', { path: '/docs', section: '' })).value).toStartWith('# Exact Documentation');
    expect(JSON.parse((await call('get_page_info', { path: '/recipes/website' })).value)).toMatchObject({
      path: '/docs/start-site',
      title: 'Build a website',
    });
    expect(JSON.parse((await call('get_page_info', { path: '/docs/' })).value)).toMatchObject({
      path: '/docs',
      title: 'Exact Documentation',
    });
    for (const [given, value, location] of [
      ['/docs', 'Opened /docs.', '/docs'],
      ['/start', 'Opened /docs/start.', '/docs/start'],
      ['/recipes/website#routes-with-parameters', 'Opened /docs/start-site.', '/docs/start-site#routes-with-parameters'],
      [`${site.origin || origin}/recipes/website.md#routes-with-parameters`, 'Opened /docs/start-site.', '/docs/start-site#routes-with-parameters'],
    ]) {
      expect([given, await call('navigate_page', { path: given })]).toMatchObject([given, { outcome: 'ok', value }]);
      await page.waitForURL(origin + location);
      await page.waitForSelector('html[data-boot-ms]');
      await page.waitForFunction(() => window.offered.length === 6);
    }
    await headingInView(page);
  }));

  test('the landing page remembers its theme', () => withPage({ reducedMotion: 'reduce', colorScheme: 'light' }, async page => {
    await visit(page, '/');
    expect(await page.locator('#landing-showcase > :last-child').getAttribute('id')).toBe('landing-footer');
    const toggle = page.getByRole('switch', { name: 'Dark mode' });
    expect(await toggle.getAttribute('aria-checked')).toBe('false');
    await toggle.click();
    await visit(page, '/');
    expect(await toggle.getAttribute('aria-checked')).toBe('true');
    expect(await page.locator('html').getAttribute('data-theme')).toBe('dark');
  }));

  test('the Exact landing page scales its artwork, copies the app prompt and Get started opens the docs homepage', () => withPage({}, async page => {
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
    expect(await page.evaluate(() => {
      const note = document.querySelector('[data-testid="agent-note"]');
      const box = note?.getBoundingClientRect();
      return {
        ignored: note?.getAttribute('data-markdown-ignore'),
        href: note?.querySelector('a')?.getAttribute('href'),
        hidden: Boolean(box && box.width <= 2 && box.height <= 2),
        overflows: document.documentElement.scrollWidth > window.innerWidth,
      };
    })).toEqual({
      ignored: 'true',
      href: 'https://exact.expo.dev/llms.txt',
      hidden: true,
      overflows: false,
    });
    expect(await readHead()).toEqual({
      canonical: `${site.origin}/`,
      markdown: `${site.origin}/index.md`,
      siteName: ogSiteName('/'),
      types: ['WebSite', 'Organization'],
      articleUrl: null,
      breadcrumbs: [],
    });

    expect(await page.locator('#landing-header, #landing-platforms, #landing-footer').evaluateAll(elements =>
      elements.map(element => getComputedStyle(element).fontSize)
    )).toEqual(['12px', '12px', '12px']);
    expect(await page.getByRole('group', { name: 'Build for', exact: true }).count()).toBe(1);
    expect(await page.getByText('Build for', { exact: true }).isVisible()).toBe(false);
    const viewport = page.viewportSize();
    for (const width of [viewport.width, 320]) {
      await page.setViewportSize({ width, height: viewport.height });
      const layout = await page.evaluate(() => {
        const box = selector => document.querySelector(selector).getBoundingClientRect();
        const header = box('#landing-header'), intro = box('#landing-intro'), copy = box('#landing-copy');
        const stage = box('#landing-icon-stage'), panel = box('#landing-showcase'), footer = box('#landing-footer');
        const start = box('[data-testid="placeholder-start-link"]'), trial = box('[data-testid="agent-prompt-copy"]');
        const platforms = box('#landing-platforms'), viewport = document.documentElement.clientWidth;
        return {
          viewport, width: stage.width, height: stage.height, copyWidth: copy.width,
          insets: [header.left, viewport - header.right, intro.left, footer.left, viewport - footer.right],
          panelInsets: [panel.left, viewport - panel.right],
          centered: stage.left + stage.width / 2 - viewport / 2,
          lift: panel.top + panel.height / 2 - stage.top - stage.height / 2,
          footerBottom: panel.bottom - footer.bottom,
          belowIntro: panel.top >= intro.bottom,
          platformsInline: Math.abs(platforms.top + platforms.height / 2 - start.top - start.height / 2) < 1,
          platformsBelow: platforms.top >= Math.max(start.bottom, trial.bottom),
          overflows: document.documentElement.scrollWidth > innerWidth,
        };
      });
      const inset = width === 320 ? 24 : 36;
      expect(layout.insets).toEqual([inset, inset, inset, inset, inset]);
      expect(layout.panelInsets).toEqual([0, 0]);
      expect(Math.abs(layout.width - Math.min(522, layout.viewport - inset * 2))).toBeLessThan(1);
      expect(Math.abs(layout.width / layout.height - 1)).toBeLessThan(0.01);
      expect(Math.abs(layout.copyWidth - Math.min(522, layout.viewport - inset * 2))).toBeLessThan(1);
      expect(Math.abs(layout.centered)).toBeLessThan(1);
      expect(Math.abs(layout.lift - 20)).toBeLessThan(1);
      expect(Math.abs(layout.footerBottom - 11)).toBeLessThan(1);
      expect(layout.belowIntro).toBe(true);
      expect(width === 320 ? layout.platformsBelow : layout.platformsInline).toBe(true);
      expect(layout.overflows).toBe(false);
    }
    await page.setViewportSize(viewport);
    const icons = await page.locator('#landing-platforms img, #landing-footer img').evaluateAll(async images => {
      await Promise.all(images.map(image => image.decode()));
      return images.map(image => ({ name: image.alt, loaded: image.naturalWidth > 0, local: new URL(image.currentSrc).origin === location.origin }));
    });
    expect(icons).toEqual(['iOS', 'macOS', 'Android', 'Windows', 'Linux', 'Expo'].map(name => ({ name, loaded: true, local: true })));
    for (const name of ['iOS', 'macOS', 'Android', 'Windows', 'Linux']) {
      const icon = page.getByRole('img', { name, exact: true });
      const target = await icon.getAttribute('aria-controls');
      expect(await page.locator(`#${target}`).getAttribute('role')).toBe('tooltip');
      expect(await page.locator(`#${target}`).textContent()).toBe(name);
    }
    const platforms = page.locator('#landing-platforms');
    for (const [name, trigger] of [['iOS', 'hover'], ['macOS', 'focus']]) {
      const icon = page.getByRole('img', { name, exact: true });
      const tooltip = page.locator(`#${await icon.getAttribute('aria-controls')}`);
      const boxes = [await icon.boundingBox(), await platforms.boundingBox()];
      if (trigger === 'hover') await icon.hover();
      else {
        await page.getByRole('img', { name: 'iOS', exact: true }).focus();
        await page.keyboard.press('Tab');
        expect(await icon.evaluate(element => element === document.activeElement)).toBe(true);
      }
      await tooltip.waitFor({ state: 'visible' });
      expect(await tooltip.innerText()).toBe(name);
      expect([await icon.boundingBox(), await platforms.boundingBox()]).toEqual(boxes);
      await page.keyboard.press('Escape');
      await tooltip.waitFor({ state: 'hidden' });
      await page.mouse.move(0, 0);
    }


    const markdown = await Bun.file(new URL('../pages/root.md', import.meta.url)).text();
    const prompt = markdown.match(/^```prompt [^\n]*\n([\s\S]*?)\n```$/m)[1];
    const source = page.getByTestId('agent-prompt').getByTestId('agent-prompt-text');
    expect(prompt).not.toContain('\n');
    expect(await source.textContent()).toBe(prompt);
    expect(await source.isVisible()).toBe(false);
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', { value: { writeText: async text => { window.copiedPrompt = text; } } });
    });
    await page.getByRole('button', { name: 'Copy trial prompt', exact: true }).click();
    await page.getByRole('button', { name: 'Copied', exact: true }).waitFor();
    expect(await page.evaluate(() => window.copiedPrompt)).toBe(prompt);

    await page.getByRole('link', { name: 'Get started', exact: true }).click();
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

    await page.getByTestId('home-card-startHere').click();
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

  test('the landing prompt stays available for manual copying when clipboard access fails', () => withPage({}, async page => {
    await visit(page, '/');
    const source = page.getByTestId('agent-prompt-text');
    const prompt = await source.textContent();
    expect(prompt.length).toBeGreaterThan(0);
    expect(await source.isVisible()).toBe(false);
    await page.evaluate(() => {
      Object.defineProperty(navigator, 'clipboard', { value: { writeText: async () => { throw new Error('Clipboard denied'); } } });
      document.execCommand = () => false;
    });
    await page.getByRole('button', { name: 'Copy trial prompt', exact: true }).click();
    await source.waitFor({ state: 'visible' });
    expect(await page.evaluate(() => getSelection().toString())).toBe(prompt);
  }));

  test('navigating between / and /docs matches direct-load head tags', () => withPage({}, async page => {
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
  }));
}
