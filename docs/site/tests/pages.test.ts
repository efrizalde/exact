import { afterAll, beforeAll, expect, test } from 'bun:test';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { marked } from 'marked';
import { site as siteConfig } from '../constants/site.ts';
import { archivedVersions, CURRENT_DOCS_VERSION, LATEST_VERSION } from '../constants/versions.ts';
import pages from '../content/pages.json';
import { bySection, checkSitemapSectionTypes, SITEMAP_SECTION_TYPES } from '../tools/page-lists.ts';
import { promptOf } from '../tools/prompts.ts';
import { defaultVersionLabel } from '../tools/snapshot-version.ts';

const latestPages = pages.filter(page => (page.version ?? LATEST_VERSION) === LATEST_VERSION);

// Pages' own rules meet the tree tools/pages.ts makes here: `wrangler pages dev` serves dist.pages as Cloudflare
// does, with its _redirects, _headers, _routes.json and _worker.js.

const site = resolve(import.meta.dir, '..');
let server: ReturnType<typeof Bun.spawn>, origin: string;

beforeAll(async () => {
  if (!existsSync(resolve(site, 'dist.pages/_worker.js'))) throw new Error('run bun run build:pages in docs/site before the Pages tests');
  const port = await new Promise<number>(done => {
    const probe = createServer().listen(0, '127.0.0.1', () => {
      const { port } = probe.address() as { port: number };
      probe.close(() => done(port));
    });
  });
  // Wrangler runs under node and starts esbuild and workerd. A process group of the server's own lets afterAll end them all.
  server = Bun.spawn(['bun', 'x', 'wrangler', 'pages', 'dev', '--ip', '127.0.0.1', '--port', String(port)], { cwd: site, stdout: 'pipe', stderr: 'inherit', detached: true });
  let output = '';
  for await (const chunk of server.stdout as ReadableStream<Uint8Array>) {
    output += new TextDecoder().decode(chunk);
    if (output.includes('Ready on')) break;
  }
  if (!output.includes('Ready on')) throw new Error(`wrangler pages dev did not start:\n${output}`);
  origin = `http://127.0.0.1:${port}`;
}, 60000);

afterAll(async () => {
  if (!server) return;
  if (groupAlive(server.pid)) process.kill(-server.pid, 'SIGKILL');
  await server.exited;
  // The group's other processes may outlive its leader by a moment.
  while (groupAlive(server.pid)) await Bun.sleep(20);
}, 10000);

// macOS answers EPERM while the group's last members are exiting but not yet reaped.
function groupAlive(group: number) {
  try {
    process.kill(-group, 0);
    return true;
  } catch (error) {
    const { code } = error as NodeJS.ErrnoException;
    if (code === 'EPERM') return true;
    if (code === 'ESRCH') return false;
    throw error;
  }
}

async function get(path: string, headers: Record<string, string> = {}) {
  const response = await fetch(origin + path, { headers, redirect: 'manual' });
  await response.arrayBuffer();
  const location = response.headers.get('Location');
  return { status: response.status, type: response.headers.get('Content-Type')?.split(';')[0] ?? null, location: location && new URL(location, origin).pathname };
}

test('a page answers at its path, and every other spelling of it redirects there once', async () => {
  const page = { status: 200, type: 'text/html', location: null };
  expect(await get('/')).toEqual(page);
  expect(await get('/docs')).toEqual(page);
  expect(await get('/docs/')).toMatchObject({ status: 301, location: '/docs' });
  expect(await get('/docs/start')).toEqual(page);
  expect(await get('/docs/learn/contract-for-humans')).toEqual(page);
  expect(await get('/docs/learn/contract-for-humans/values-and-types')).toEqual(page);
  expect(await get('/learn/contract-for-humans/navigation-and-documents')).toMatchObject({ status: 301, location: '/docs/learn/contract-for-humans/routes-and-overlays' });
  expect(await get('/docs/learn/contract-for-humans/run-an-app')).toMatchObject({ status: 301, location: '/docs/start' });
  expect(await get('/docs/exact2/learn/contract-for-humans/run-an-app')).toEqual(page);
  for (const guide of ['forma', 'styles', 'motion', 'studio']) {
    expect(await get(`/docs/learn/${guide}`)).toEqual(page);
  }
  expect(await get('/docs/reference/controls')).toEqual(page);
  expect(await get('/docs/exact2/reference/controls')).toEqual(page);
  expect(await get('/docs/start/')).toMatchObject({ status: 301, location: '/docs/start' });
  expect(await get('/docs/start.html')).toMatchObject({ status: 308, location: '/docs/start' });
  expect(await get('/start')).toMatchObject({ status: 301, location: '/docs/start' });
  expect(await get('/start/')).toMatchObject({ status: 301, location: '/docs/start' });
  expect(await get('/start-here')).toMatchObject({ status: 301, location: '/docs/start' });
  expect(await get('/developers')).toMatchObject({ status: 301, location: '/docs/start' });
  expect(await get('/recipes/website')).toMatchObject({ status: 301, location: '/docs/start-site' });
  expect(await get('/agents')).toMatchObject({ status: 301, location: '/docs/agents' });
  expect(await get('/docs/latest')).toMatchObject({ status: 301, location: '/docs' });
  expect(await get('/docs/latest/')).toMatchObject({ status: 301, location: '/docs' });
  expect(await get('/docs/latest/start-site')).toMatchObject({ status: 301, location: '/docs/start-site' });
  expect(await get('/nope')).toEqual({ status: 404, type: 'text/html', location: null });
});

test('an Exact 2 path goes to the Exact 3 page that covers it, or else to its archived copy', async () => {
  for (const [oldPath, target] of [
    ['/reference/controls', '/docs/reference/controls'],
    ['/docs/reference/pitfalls/porting-a-mobile-app', '/docs/exact2/reference/pitfalls/porting-a-mobile-app'],
    ['/reference/pitfalls/porting-a-mobile-app', '/docs/exact2/reference/pitfalls/porting-a-mobile-app'],
    ['/docs/recipes/game', '/docs/learn/games'],
    ['/recipes/game', '/docs/learn/games'],
    ['/docs/recipes/over-the-air-updates', '/docs/updates'],
    ['/recipes/over-the-air-updates', '/docs/updates'],
    ['/docs/recipes/porting-and-release', '/docs/exact2/recipes/porting-and-release'],
    ['/recipes/porting-and-release', '/docs/exact2/recipes/porting-and-release'],
  ]) {
    expect([oldPath, await get(oldPath)]).toMatchObject([oldPath, { status: 301, location: target }]);
  }
});

test('old Markdown URLs and Accept: text/markdown on old root paths 301 redirect to /docs/...md, while /docs serves Markdown', async () => {
  const asksMarkdown = { Accept: 'text/markdown, text/html;q=0.8' };
  expect(await get('/docs', asksMarkdown)).toEqual({ status: 200, type: 'text/markdown', location: null });
  expect(await get('/docs.md')).toEqual({ status: 200, type: 'text/markdown', location: null });
  const docsCopy = await fetch(`${origin}/docs.md`);
  if (siteConfig.origin) expect(docsCopy.headers.get('Link')).toContain(`<${siteConfig.origin}/docs>; rel="canonical"`);
  for (const [oldPath, targetMd] of [
    ['/start', '/docs/start.md'],
    ['/start/', '/docs/start.md'],
    ['/start-here', '/docs/start.md'],
    ['/recipes/website', '/docs/start-site.md'],
    ['/agents', '/docs/agents.md'],
    ['/docs/latest', '/docs.md'],
    ['/docs/latest/', '/docs.md'],
    ['/docs/latest/start-site', '/docs/start-site.md'],
  ]) {
    expect([oldPath, await get(oldPath, asksMarkdown)]).toMatchObject([oldPath, { status: 301, location: targetMd }]);
  }
  for (const [oldMd, targetMd] of [
    ['/reference/controls.md', '/docs/reference/controls.md'],
    ['/start.md', '/docs/start.md'],
    ['/start-here.md', '/docs/start.md'],
    ['/recipes/website.md', '/docs/start-site.md'],
    ['/learn/contract-for-humans/values-and-types.md', '/docs/learn/contract-for-humans/values-and-types.md'],
    ['/agents.md', '/docs/agents.md'],
    ['/docs/latest.md', '/docs.md'],
    ['/docs/latest/start-site.md', '/docs/start-site.md'],
  ]) {
    expect([oldMd, await get(oldMd)]).toMatchObject([oldMd, { status: 301, location: targetMd }]);
  }
});

test('static redirect fallbacks carry canonical /docs/... and noindex, and sitemap.xml/llms.txt/redirects stay within Pages caps', async () => {
  for (const [oldPath, targetPath] of [['start', '/docs/start'], ['recipes/website', '/docs/start-site']]) {
    const html = await Bun.file(resolve(site, 'dist', oldPath, 'index.html')).text();
    expect(html).toContain(`<link rel="canonical" href="${siteConfig.origin}${targetPath}">`);
    expect(html).toContain('<meta name="robots" content="noindex">');
  }
  const redirectsText = await Bun.file(resolve(site, 'dist.pages/_redirects')).text();
  const redirectCount = redirectsText.split('\n').filter(line => line.trim() && !line.startsWith('#')).length;
  expect(redirectCount).toBeGreaterThan(0);
  expect(redirectCount).toBeLessThanOrEqual(2000);
  const sitemapXml = await Bun.file(resolve(site, 'dist.pages/sitemap.xml')).text();
  const locs = [...sitemapXml.matchAll(/<loc>([^<]+)<\/loc>/g)].map(match => match[1]);
  expect(locs).toContain(`${siteConfig.origin}/`);
  expect(locs).toContain(`${siteConfig.origin}/docs`);
  expect(locs).toContain(`${siteConfig.origin}/docs/start`);
  expect(locs.filter(loc => loc !== `${siteConfig.origin}/` && loc !== `${siteConfig.origin}/docs`).every(loc => loc.startsWith(`${siteConfig.origin}/docs/`))).toBe(true);
});

test('a path that is not a page redirects by its rule in constants/redirects.ts', async () => {
  expect(await get('/llms-full.txt')).toMatchObject({ status: 301, location: '/llms.txt' });
  expect(await get('/llms.txt')).toEqual({ status: 200, type: 'text/plain', location: null });
});

test('The Exact 2 archive lists every recipe in name order', () => {
  const expected = readdirSync(resolve(site, '../versions/exact2/recipes'), { withFileTypes: true })
    .filter(entry => entry.isFile() && entry.name.endsWith('.md'))
    .map(entry => `/docs/exact2/recipes/${entry.name.slice(0, -3)}`)
    .sort();
  expect(pages.filter(page => page.version === 'exact2' && page.section === 'Recipes').map(page => page.path)).toEqual(expected);
});

test("llms.txt lists the pages in the sidebar's order, under its sections, with a split guide's pages below it", async () => {
  const text = await Bun.file(resolve(site, 'dist.pages/llms.txt')).text();
  const listed = text.split('\n').filter(line => line.startsWith('## ') || /^ *- \[/.test(line))
    .map(line => line.startsWith('## ') ? line : `${/^ */.exec(line)![0]}${/\]\((?:https?:\/\/[^/)]+)?(\/[^)]*)\.md\)/.exec(line)![1]}`);
  const expected = [...new Set(latestPages.map(page => page.section))].flatMap(section => [
    `## ${section}`,
    ...latestPages.filter(page => page.section === section).map(page => {
      const first = latestPages.find(guide => guide.source === page.source);
      const indent = first !== page && first?.path !== '/' ? '    ' : '';
      return `${indent}${page.path === '/' ? '/index' : page.path}`;
    }),
  ]);
  expect(listed).toEqual(expected);
});

test('a page nests below a guide only when it is one of the pages the guide was split into', () => {
  const page = (path: string, source: string, section = 'Learn') => ({ path, title: path, source, section });
  const listed = [page('/', 'home.md', 'Home'), page('/docs', 'home.md', 'Home'), page('/guide', 'guide.md'), page('/guide/install', 'guide.md'), page('/guide/faq', 'faq.md')];
  expect(bySection(listed, p => p.path, () => '')).toBe('## Home\n\n- [/](/)'.concat('\n- [/docs](/docs)\n\n## Learn\n\n- [/guide](/guide)\n    - [/guide/install](/guide/install)\n- [/guide/faq](/guide/faq)'));
});

test('every recipe has a Markdown prompt that names its source', async () => {
  const problems: string[] = [];
  for (const page of pages.filter(page => page.version === 'exact2' && page.section === 'Recipes')) {
    const source = `docs/${page.source}`;
    const markdown = await Bun.file(resolve(site, 'dist.pages', `${page.path.slice(1)}.md`)).text();
    const prompt = marked.lexer(markdown).find(token => token.type === 'code' && token.lang?.split(/\s+/, 1)[0] === 'prompt');
    if (!prompt?.text.includes(source)) problems.push(`${source} has no prompt naming its source`);
    if (prompt?.text.includes('github.com/expo/exact/blob/main/docs/')) problems.push(`${source} points to the Exact 3 branch`);
    if (prompt && /\{\{[^{}]*\}\}/.test(prompt.raw)) problems.push(`${source} has an unresolved prompt placeholder`);
  }
  expect(problems).toEqual([]);
});

test('a recipe uses its own prompt or expands both source references in the folder prompt', () => {
  const dir = mkdtempSync(join(tmpdir(), 'exact-recipe-prompts-'));
  try {
    mkdirSync(join(dir, 'recipes'));
    const own = 'recipes/own.md';
    const inherited = 'recipes/new-$&.md';
    const dedicated = '```prompt Dedicated\nRead docs/recipes/own.md.\n```';
    writeFileSync(join(dir, own), dedicated);
    copyFileSync(resolve(site, '../versions/exact2/prompts/recipes.md'), join(dir, 'recipes.md'));
    writeFileSync(join(dir, '..md'), 'A top-level document has no folder prompt.');

    const fallback = promptOf(dir, inherited);
    const prompt = marked.lexer(fallback.text).find(token => token.type === 'code' && token.lang?.split(/\s+/, 1)[0] === 'prompt');
    expect({
      dedicated: promptOf(dir, own),
      fromFolder: fallback.fromFolder,
      remoteSource: prompt?.text.includes(`https://github.com/expo/exact/blob/main/docs/${inherited}`),
      checkoutSource: prompt?.text.includes(` docs/${inherited}`),
      placeholders: prompt?.text.match(/\{\{[^{}]*\}\}/g) ?? [],
      topLevel: promptOf(dir, 'guide.md'),
    }).toEqual({
      dedicated: { text: `${dedicated}\n\n`, fromFolder: false },
      fromFolder: true,
      remoteSource: true,
      checkoutSource: true,
      placeholders: [],
      topLevel: { text: '', fromFolder: false },
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('a chat fetcher gets Markdown at a published page path', async () => {
  const fetcher = { Accept: 'text/html', 'User-Agent': 'Claude-User/1.0' };
  expect(await get('/docs', fetcher)).toEqual({ status: 200, type: 'text/markdown', location: null });
  expect(await get('/docs/', fetcher)).toMatchObject({ status: 301, location: '/docs' });
  expect(await get('/docs/exact2/learn/contract-for-humans/run-an-app', fetcher)).toEqual({ status: 200, type: 'text/markdown', location: null });
  expect(await get('/docs/start/', fetcher)).toMatchObject({ status: 301, location: '/docs/start' });
  expect(await get('/sitemap', fetcher)).toEqual({ status: 404, type: 'text/html', location: null });
});

test("a page sends the site's WebMCP origin trial token next to the discovery headers", async () => {
  const response = await fetch(`${origin}/docs/start`, { method: 'HEAD' });
  expect([response.status, response.headers.get('Origin-Trial'), response.headers.get('X-Llms-Txt')])
    .toEqual([200, siteConfig.webmcpOriginTrialToken, '/llms.txt']);
  expect(response.headers.get('Link')).toContain('</llms.txt>; rel="llms-txt"');
  const VERSION_SIGNATURE_AND_LENGTH_BYTES = 69;
  const token = Buffer.from(siteConfig.webmcpOriginTrialToken, 'base64').subarray(VERSION_SIGNATURE_AND_LENGTH_BYTES);
  const { origin: tokenOrigin, feature, expiry } = JSON.parse(token.toString());
  expect([tokenOrigin, feature]).toEqual([`${siteConfig.origin}:443`, 'WebMCP']);
  expect(expiry * 1000).toBeGreaterThan(Date.now());
});

test('a JSON HEAD 404 carries the Pages discovery headers', async () => {
  const response = await fetch(`${origin}/nope`, { method: 'HEAD', headers: { Accept: 'application/json' } });
  expect([response.status, response.headers.get('Content-Type'), response.headers.get('Vary'), response.headers.get('X-Llms-Txt')])
    .toEqual([404, 'application/json; charset=utf-8', 'Accept', '/llms.txt']);
  expect(response.headers.get('Link')).toContain('</llms.txt>; rel="llms-txt"');
  expect([response.headers.get('Access-Control-Allow-Origin'), response.headers.get('Cache-Control')]).toEqual(['*', 'no-store']);
  expect(await response.text()).toBe('');
});

test('a page answers 406 with the Pages discovery headers when Accept names no type the site serves', async () => {
  const response = await fetch(`${origin}/docs/start`, { headers: { Accept: 'application/x-content-negotiation-probe' } });
  expect([response.status, response.headers.get('Content-Type'), response.headers.get('Vary'), response.headers.get('X-Llms-Txt'), response.headers.get('Access-Control-Allow-Origin')])
    .toEqual([406, 'text/plain; charset=utf-8', 'Accept, User-Agent', '/llms.txt', '*']);
  expect(response.headers.get('Link')).toContain('</llms.txt>; rel="llms-txt"');
  expect(await response.text()).toContain(`text/markdown: ${origin}/docs/start.md`);
});

test('Markdown, the worker and the files it does not see', async () => {
  const response = await fetch(`${origin}/docs/start`, { headers: { Accept: 'text/markdown' } });
  // The build writes sitemap.xml only with an origin, and names it only then.
  const link = existsSync(resolve(site, 'dist.pages/sitemap.xml')) ? '</llms.txt>; rel="llms-txt", </sitemap.xml>; rel="sitemap"' : '</llms.txt>; rel="llms-txt"';
  const startLink = siteConfig.origin ? `${link}, <${siteConfig.origin}/docs/start>; rel="canonical"` : link;
  expect([response.status, response.headers.get('Content-Type'), response.headers.get('Vary'), response.headers.get('Link'), response.headers.get('X-Llms-Txt'), response.headers.get('X-Robots-Tag')])
    .toEqual([200, 'text/markdown; charset=utf-8', 'Accept, User-Agent', startLink, '/llms.txt', 'noindex']);
  expect((await response.text()).startsWith('---\ntitle: ')).toBe(true);
  expect(await get('/docs/start.md')).toEqual({ status: 200, type: 'text/markdown', location: null });
  const copy = await fetch(`${origin}/docs/start.md`);
  expect(copy.headers.get('Link')).toBe(startLink);
  expect(await get('/nope.md')).toEqual({ status: 404, type: 'text/markdown', location: null });

  const file = await fetch(`${origin}/assets/content/site-data.json`);
  expect([file.status, file.headers.get('X-Robots-Tag')]).toEqual([200, null]);
  expect(await get('/openapi.json', { Accept: 'application/json' })).toEqual({ status: 404, type: 'application/json', location: null });
  expect(await get('/.well-known/mcp.json')).toEqual({ status: 404, type: 'application/json', location: null });
  for (const path of ['/assets/markdown/startHere.md', '/assets/markdown/tools/startHere.json']) {
    const copy = await fetch(`${origin}${path}`);
    expect([path, copy.status, copy.headers.get('X-Robots-Tag')]).toEqual([path, 200, 'noindex']);
  }
});

test("a font named by its content is cached for a year, so the browser does not request it again when the runtime replaces the page's sheet", async () => {
  const files: string[] = Object.values((await Bun.file(resolve(site, 'dist.pages/routes.json')).json()).files);
  const fonts = files.filter(f => f.startsWith('assets/fonts/'));
  expect(fonts.length).toBeGreaterThan(0);
  for (const path of fonts) {
    const font = await fetch(`${origin}/${path}`, { method: 'HEAD' });
    expect([path, font.status, font.headers.get('Content-Type'), font.headers.get('Cache-Control')]).toEqual([path, 200, 'font/woff2', 'public, max-age=31536000, immutable']);
  }
  const unnamed = await fetch(`${origin}/assets/fonts/Inter-Regular.woff2`, { method: 'HEAD' });
  expect([unnamed.status, unnamed.headers.get('Cache-Control')]).toEqual([200, null]);
});

test('a page links no style sheet, which would block its first paint, and carries the scrollbar style in its head', async () => {
  const html = await (await fetch(`${origin}/docs/start`)).text();
  expect(html).not.toContain('rel="stylesheet"');
  expect(html).toContain('<style>:root { scrollbar-gutter: stable; }');
});

test('root serves exact.expo.dev OG tags while /docs and /docs/* serve Exact Documentation', async () => {
  const titleOf = (html: string) => html.match(/<title[^>]*>([^<]*)<\/title>/)?.[1] ?? null;
  const metaOf = (html: string, attr: string) => html.match(new RegExp(`<meta ${attr} content="([^"]*)"`))?.[1] ?? null;
  const [rootHtml, docsHtml, startHtml] = await Promise.all(['/', '/docs', '/docs/start'].map(async path => (await fetch(`${origin}${path}`)).text()));
  expect([
    titleOf(rootHtml),
    metaOf(rootHtml, 'property="og:site_name"'),
    metaOf(rootHtml, 'property="og:title"'),
    metaOf(rootHtml, 'name="twitter:title"'),
  ]).toEqual(['Exact', 'exact.expo.dev', 'exact.expo.dev', 'exact.expo.dev']);
  expect([
    titleOf(docsHtml),
    metaOf(docsHtml, 'property="og:site_name"'),
    metaOf(docsHtml, 'property="og:title"'),
    metaOf(docsHtml, 'name="twitter:title"'),
  ]).toEqual([siteConfig.homeTitle, 'Exact Documentation', 'Exact Documentation', 'Exact Documentation']);
  expect([
    titleOf(startHtml),
    metaOf(startHtml, 'property="og:site_name"'),
    metaOf(startHtml, 'property="og:title"'),
    metaOf(startHtml, 'name="twitter:title"'),
  ]).toEqual(['Run your first Exact app - Exact Docs', 'Exact Documentation', 'Run your first Exact app', 'Run your first Exact app']);
});

test("content-named scripts and fonts are cached for a year, and unhashed files under /assets/ get the host's default", async () => {
  const files: string[] = Object.values((await Bun.file(resolve(site, 'dist.pages/routes.json')).json()).files);
  const cacheControlOf = async (path: string) => (await fetch(`${origin}/${path}`, { method: 'HEAD' })).headers.get('Cache-Control');
  const immutable = 'public, max-age=31536000, immutable';
  for (const script of files.filter(f => f.endsWith('.js'))) {
    expect(await cacheControlOf(script)).toBe(immutable);
  }
  expect(await cacheControlOf('assets/analytics.js')).toBeNull();
});

test('prose mentioning exactStream does not bundle ts-stream or iframe CSS into the docs build', async () => {
  const routes = await Bun.file(resolve(site, 'dist.pages/routes.json')).json();
  const files: string[] = Object.values(routes.files);
  expect(files.some(f => f.startsWith('ts-stream-'))).toBe(false);
  const html = await (await fetch(`${origin}/docs/start`)).text();
  expect(html).not.toContain('ts-stream-');
  expect(html).not.toContain('#exact-root iframe');
});

test.if(existsSync(resolve(site, 'dist.pages/sitemap.xml')))('the agent catalog answers at /.well-known/ard.json and /.well-known/ai-catalog.json with the same entries, each at a URL on the site', async () => {
  const [ard, catalog] = await Promise.all(['/.well-known/ard.json', '/.well-known/ai-catalog.json'].map(path => fetch(origin + path)));
  expect([ard.status, ard.headers.get('Content-Type'), catalog.status, catalog.headers.get('Content-Type')]).toEqual([200, 'application/ai-catalog+json', 200, 'application/ai-catalog+json']);
  const body = await ard.json();
  expect(await catalog.json()).toEqual(body);
  expect(body.specVersion).toBe('1.0');
  expect(body.entries.map((entry: { identifier: string }) => entry.identifier.split(':').slice(-2).join(':'))).toEqual(['docs:llms-txt', 'docs:sitemap', 'docs:agents', 'mcp:docs']);
  expect(body.entries[1].representativeQueries).toContainEqual(expect.stringContaining('app-owned module'));
  for (const entry of body.entries) {
    expect(entry.identifier).toMatch(/^urn:air:[a-z0-9.-]+:(docs|mcp):[a-z0-9-]+$/);
    expect([typeof entry.displayName, typeof entry.type, typeof entry.description, entry.representativeQueries.length >= 2]).toEqual(['string', 'string', 'string', true]);
    expect((await fetch(origin + new URL(entry.url).pathname)).status).toBe(200);
  }
  expect(body.entries.at(-1)).toMatchObject({ type: 'application/mcp-server-card+json', url: `${siteConfig.origin}/mcp/server-card` });
});

test('the MCP endpoint and its card reach the worker through Pages, and its tools read the build\'s Markdown and llms.txt', async () => {
  const post = async (id: number, method: string, params: object) => {
    const response = await fetch(`${origin}/mcp`, { method: 'POST', headers: { 'Content-Type': 'application/json', Accept: 'application/json, text/event-stream' }, body: JSON.stringify({ jsonrpc: '2.0', id, method, params }) });
    return [response.status, (await response.json()).result];
  };
  const [status, handshake] = await post(1, 'initialize', { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'pages-test', version: '1.0.0' } });
  expect([status, handshake.serverInfo.name]).toEqual([200, 'dev.expo.exact/docs']);
  const textOf = async (id: number, name: string, args: object) => (await post(id, 'tools/call', { name, arguments: args }))[1].content[0].text;
  expect(await textOf(2, 'get_page_markdown', { path: '/docs/start' })).toBe(await (await fetch(`${origin}/docs/start.md`)).text());
  expect(await textOf(3, 'get_page_markdown', { path: '/start' })).toBe(await (await fetch(`${origin}/docs/start.md`)).text());
  expect(await textOf(4, 'get_page_markdown', { path: '/docs' })).toBe(await (await fetch(`${origin}/docs.md`)).text());
  expect(await textOf(5, 'get_site_overview', {})).toBe(await (await fetch(`${origin}/llms.txt`)).text());
  expect(handshake.serverInfo.version).toMatch(/^\d{4}\.\d{1,2}\.\d{1,2}\+[0-9a-f]{12}$/);
  const card = await fetch(`${origin}/mcp/server-card`);
  expect([card.status, card.headers.get('Content-Type'), (await card.json()).remotes[0].url]).toEqual([200, 'application/mcp-server-card+json', `${origin}/mcp`]);
  const [, listed] = await post(6, 'tools/list', {});
  const refusals = await Promise.all(['start', ''].map((path, i) => textOf(7 + i, 'get_page_markdown', { path })));
  const named = [...JSON.stringify([handshake.instructions, listed.tools, refusals]).matchAll(/\/docs\/[\w/-]+/g)].map(([path]) => path);
  expect(named.length).toBeGreaterThan(0);
  expect(named.filter(path => !latestPages.some(page => page.path === path))).toEqual([]);
});

test("sitemap.md gives each page its section's type and names what to read first", async () => {
  const sitemap = await Bun.file(resolve(site, 'dist.pages/sitemap.md')).text();
  const entry = (path: string) => sitemap.split('\n').find(line => line.includes(`](${siteConfig.origin}${path}.md) |`));
  const start = latestPages.find(page => page.path === '/docs/start')!;
  const startSite = latestPages.find(page => page.path === '/docs/start-site')!;
  expect(entry('/docs/examples/notes')).toContain(' | Type: Example | ');
  expect(entry('/docs/updates')).toContain(' | Type: How-to | ');
  expect(entry('/docs/platforms')).toContain(' | Type: Guide | ');
  for (const platform of ['ios', 'android', 'macos', 'linux', 'windows', 'terminal']) {
    expect(entry(`/docs/platforms/${platform}`)).toContain(`](${siteConfig.origin}/docs/platforms.md)`);
  }
  for (const path of ['/docs/learn/data', '/docs/learn/interactions', '/docs/platforms']) {
    expect(entry(path)).toContain(` | Prerequisites: [${start.title}](${siteConfig.origin}/docs/start.md)`);
  }
  for (const path of ['/docs/learn/data-on-the-web', '/docs/learn/browser-interactions', '/docs/reference/elements', '/docs/reference/web']) {
    expect(entry(path)).toContain(` | Prerequisites: [${startSite.title}](${siteConfig.origin}/docs/start-site.md)`);
  }
  expect(() => checkSitemapSectionTypes(['Core', 'Modules', 'Games', 'CLI & config', 'Language & UI', 'Web & games'])).not.toThrow();
  expect([
    SITEMAP_SECTION_TYPES.Core,
    SITEMAP_SECTION_TYPES.Modules,
    SITEMAP_SECTION_TYPES.Games,
    SITEMAP_SECTION_TYPES['CLI & config'],
    SITEMAP_SECTION_TYPES['Language & UI'],
    SITEMAP_SECTION_TYPES['Web & games'],
  ]).toEqual(['Guide', 'Guide', 'Guide', 'Reference', 'Reference', 'Reference']);
  expect(() => checkSitemapSectionTypes(['Learn', 'Unknown'])).toThrow('Unknown');
  const missingHtml = await (await fetch(`${origin}/nope`)).text();
  expect(missingHtml).toContain('Build a website');
  expect(missingHtml).not.toContain('Website recipe');
});

for (const archived of archivedVersions) test(`${archived.label} serves the archive banner, noindex HTML, Markdown and llms.txt, and stays out of sitemap.xml`, async () => {
  const prefix = `/docs/${archived.id}`;
  expect(await get(prefix)).toMatchObject({ status: 301, location: `${prefix}/start` });
  expect(await get(`${prefix}/`)).toMatchObject({ status: 301, location: `${prefix}/start` });
  expect(await get(`${prefix}.md`)).toMatchObject({ status: 301, location: `${prefix}/start.md` });
  for (const path of [prefix, `${prefix}/`]) {
    expect([path, await get(path, { Accept: 'text/markdown' })]).toMatchObject([path, { status: 301, location: `${prefix}/start.md` }]);
  }

  const htmlRes = await fetch(`${origin}${prefix}/start`);
  const html = await htmlRes.text();
  expect([htmlRes.status, htmlRes.headers.get('X-Robots-Tag')]).toEqual([200, 'noindex']);
  expect(html).toContain('<meta name="robots" content="noindex, follow">');
  expect(html).toContain(`You are viewing archived ${archived.label} docs.`);
  expect(html).toContain(`Switch to ${defaultVersionLabel(CURRENT_DOCS_VERSION)}`);

  const mdRes = await fetch(`${origin}${prefix}/start.md`);
  const md = await mdRes.text();
  expect([mdRes.status, mdRes.headers.get('X-Robots-Tag')]).toEqual([200, 'noindex']);
  expect(md).toContain(`version: ${JSON.stringify(archived.id)}`);
  expect(md).toContain('archived: true');
  expect(md).toContain(`For the latest documentation, fetch: ${siteConfig.origin}/llms.txt`);

  const negotiated = await fetch(`${origin}${prefix}/start`, { headers: { Accept: 'text/markdown' } });
  expect([negotiated.status, negotiated.headers.get('Content-Type'), negotiated.headers.get('X-Robots-Tag')])
    .toEqual([200, 'text/markdown; charset=utf-8', 'noindex']);
  expect(await negotiated.text()).toBe(md);

  const versionLlms = await fetch(`${origin}${prefix}/llms.txt`);
  expect([versionLlms.status, versionLlms.headers.get('X-Robots-Tag')]).toEqual([200, 'noindex']);
  expect(await versionLlms.text()).toContain(`${siteConfig.origin}${prefix}/start.md`);

  const rootLlms = await Bun.file(resolve(site, 'dist.pages/llms.txt')).text();
  expect(rootLlms).toContain(`[${archived.label}](${siteConfig.origin}${prefix}/llms.txt)`);
  expect(rootLlms).not.toContain(`${siteConfig.origin}${prefix}/start.md`);

  const sitemapXml = await Bun.file(resolve(site, 'dist.pages/sitemap.xml')).text();
  expect(sitemapXml).not.toContain(`${prefix}/`);

  const headersText = await Bun.file(resolve(site, 'dist.pages/_headers')).text();
  expect(headersText).toContain(`${prefix}/*\n  X-Robots-Tag: noindex`);

  const mcpRes = await fetch(`${origin}/mcp`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Accept: 'application/json' },
    body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'get_page_markdown', arguments: { path: `${prefix}/start` } } }),
  });
  expect((await mcpRes.json()).result.content[0].text).toBe(md);
});
