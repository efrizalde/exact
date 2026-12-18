import { expect, test } from 'bun:test';
import { prefersMarkdown as serverPrefersMarkdown } from '../../../tools/browser/origin.mjs';
import { search } from '../constants/search.ts';
import { site as siteConfig } from '../constants/site.ts';
import { collect, visitor } from '../worker/analytics.ts';
import createWorker, { prefersMarkdown } from '../worker/index.ts';

const HTML = { 'Content-Type': 'text/html; charset=utf-8' };
const MARKDOWN = { 'Content-Type': 'text/markdown; charset=utf-8' };
const JSON_TYPE = 'application/json; charset=utf-8';
const discovery = { Link: '</llms.txt>; rel="llms-txt"', 'X-Llms-Txt': '/llms.txt' };
// Pages' answers: a file at its path, a page at its path without .html, and 404.html for anything else.
const FILES: Record<string, [string, Record<string, string>]> = {
  '/': ['home page', HTML],
  '/index.md': ['# Home', MARKDOWN],
  '/docs': ['docs home page', HTML],
  '/docs.md': ['# Docs Home', MARKDOWN],
  '/docs/start': ['start page', HTML],
  '/docs/start.md': ['# Start', MARKDOWN],
  '/.exact/install/': ['install page', HTML],
  '/404.md': ['# Page not found', MARKDOWN],
  '/app.plan': ['plan', { 'Content-Type': 'application/octet-stream' }],
  '/sitemap.md': ['# Sitemap', MARKDOWN],
  '/llms.txt': ['# Exact Docs', { 'Content-Type': 'text/plain; charset=utf-8' }],
};
const REDIRECTS: Record<string, string> = {
  '/docs/': '/docs',
  '/docs/start/': '/docs/start',
  '/start': '/docs/start',
  '/start/': '/docs/start',
  '/start.md': '/docs/start.md',
};
const worker = createWorker(['/', '/docs', '/docs/start']);
const env = {
  ASSETS: {
    async fetch(request: Request) {
      const { pathname, search } = new URL(request.url);
      if (Object.hasOwn(REDIRECTS, pathname)) return new Response(null, { status: 301, headers: { Location: `${REDIRECTS[pathname]}${search}` } });
      const [body, headers] = FILES[pathname] ?? [];
      if (body === undefined) return new Response('not found page', { status: 404, headers: { ...HTML, ...discovery } });
      if (request.headers.get('If-None-Match') === '"current"') return new Response(null, { status: 304, headers });
      return new Response(body, { headers });
    },
  },
};

async function get(path: string, headers: Record<string, string> = {}, origin = 'https://docs.example.com') {
  const response = await worker.fetch(new Request(origin + path, { headers }), env);
  return { status: response.status, type: response.headers.get('Content-Type'), vary: response.headers.get('Vary'), location: response.headers.get('Location'), robots: response.headers.get('X-Robots-Tag'), body: await response.text() };
}
const asksMarkdown = { Accept: 'text/markdown, text/html;q=0.8' };
const asksHtml = { Accept: 'text/html' };
const asksJson = { Accept: 'application/json' };
const fetcher = { 'User-Agent': 'Claude-User/1.0' };

test('a request that prefers text/markdown gets the page as Markdown, and any other its HTML', async () => {
  expect(await get('/docs/start', asksMarkdown)).toMatchObject({ status: 200, type: MARKDOWN['Content-Type'], body: '# Start' });
  expect(await get('/', asksMarkdown)).toMatchObject({ status: 200, body: '# Home' });
  expect(await get('/docs', asksMarkdown)).toMatchObject({ status: 200, type: MARKDOWN['Content-Type'], body: '# Docs Home' });
  expect(await get('/docs', asksHtml)).toMatchObject({ status: 200, type: HTML['Content-Type'], body: 'docs home page' });
  expect(await get('/docs/', asksHtml)).toMatchObject({ status: 301, location: '/docs' });
  expect(await get('/docs/start', { Accept: 'text/html, text/markdown;q=0.5' })).toMatchObject({ status: 200, type: HTML['Content-Type'], body: 'start page' });
  expect(await get('/docs/start.md')).toMatchObject({ status: 200, vary: null, body: '# Start' });
  expect(await get('/docs.md')).toMatchObject({ status: 200, vary: null, body: '# Docs Home' });
  expect(await get('/.exact/install/', asksMarkdown)).toMatchObject({ status: 200, vary: 'Accept', body: 'install page' });
  expect(await get('/app.plan', asksMarkdown)).toMatchObject({ status: 200, vary: null, body: 'plan' });
});

test('moved root HTML, Markdown, and Accept: text/markdown requests 301 redirect cleanly to /docs/...', async () => {
  for (const path of ['/start', '/start/']) {
    expect([path, await get(path, asksHtml)]).toMatchObject([path, { status: 301, location: '/docs/start', vary: 'Accept' }]);
    expect([path, await get(path, asksMarkdown)]).toMatchObject([path, { status: 301, location: '/docs/start.md', vary: 'Accept' }]);
    expect([path, await get(path, { ...asksHtml, ...fetcher })]).toMatchObject([path, { status: 301, location: '/docs/start', vary: 'Accept' }]);
  }
  expect(await get('/start?utm=1', asksMarkdown)).toMatchObject({ status: 301, location: '/docs/start.md?utm=1', vary: 'Accept' });
  expect(await get('/start.md')).toMatchObject({ status: 301, location: '/docs/start.md', vary: null });
  const head = await worker.fetch(new Request('https://docs.example.com/start.md', { method: 'HEAD' }), env);
  expect([head.status, head.headers.get('Location'), head.headers.get('Link')]).toEqual([301, '/docs/start.md', null]);
  const seenHosts: string[] = [];
  const originProbe = {
    ASSETS: {
      async fetch(request: Request) {
        seenHosts.push(new URL(request.url).host);
        return new Response('not found', { status: 404, headers: HTML });
      },
    },
  };
  await worker.fetch(new Request('https://docs.example.com//evil.example/start', { headers: asksMarkdown }), originProbe);
  expect(seenHosts.every(host => host === 'docs.example.com')).toBe(true);
});

test('both page representations vary by Accept and User-Agent, including 304 responses', async () => {
  for (const headers of [asksHtml, asksMarkdown, { ...asksHtml, ...fetcher }]) {
    expect(await get('/docs/start', headers)).toMatchObject({ status: 200, vary: 'Accept, User-Agent' });
    expect(await get('/docs/start', { ...headers, 'If-None-Match': '"current"' })).toMatchObject({ status: 304, vary: 'Accept, User-Agent' });
  }
});

test('an agent that fetches a page for a person in a chat gets its Markdown without asking', async () => {
  for (const agent of ['Mozilla/5.0 AppleWebKit/537.36 (KHTML, like Gecko); compatible; ChatGPT-User/1.0; +https://openai.com/bot', 'Claude-User/1.0', 'Perplexity-User/1.0']) {
    expect(await get('/docs/start', { ...asksHtml, 'User-Agent': agent })).toMatchObject({ status: 200, type: MARKDOWN['Content-Type'], body: '# Start' });
  }
  expect(await get('/docs/start', { ...asksMarkdown, ...fetcher })).toMatchObject({ body: '# Start' });
});

test('a chat fetcher can omit Accept or send a wildcard range', async () => {
  expect(await get('/docs/start', fetcher)).toMatchObject({ type: MARKDOWN['Content-Type'], body: '# Start' });
  expect(await get('/docs/start', { ...fetcher, Accept: '*/*' })).toMatchObject({ type: MARKDOWN['Content-Type'], body: '# Start' });
});

test('a chat fetcher leaves a trailing slash for Pages to redirect', async () => {
  expect(await get('/docs/', { ...asksHtml, ...fetcher })).toMatchObject({ status: 301, location: '/docs' });
  expect(await get('/docs/start/', { ...asksHtml, ...fetcher })).toMatchObject({ status: 301, location: '/docs/start' });
});

test('a chat fetcher leaves a standalone Markdown file at its own URL', async () => {
  expect(await get('/sitemap', { ...asksHtml, ...fetcher })).toMatchObject({ status: 404, type: HTML['Content-Type'] });
  expect(await get('/sitemap.md', { ...asksHtml, ...fetcher })).toMatchObject({ status: 200, body: '# Sitemap' });
});

test('a chat fetcher gets the Pages answer for installation and missing paths', async () => {
  expect(await get('/.exact/install/', fetcher)).toMatchObject({ status: 200, vary: 'Accept', body: 'install page' });
  expect(await get('/nope', fetcher)).toMatchObject({ status: 404, type: HTML['Content-Type'], body: 'not found page' });
});

test('a chat fetcher matches by its whole product name', async () => {
  for (const agent of ['ClaudeBot/1.0', 'Claude-User-Crawler/1.0', 'My-Perplexity-User/1.0', 'Claude-User.Crawler/1.0', 'Other/Claude-User']) {
    expect(await get('/docs/start', { ...asksHtml, 'User-Agent': agent })).toMatchObject({ type: HTML['Content-Type'], body: 'start page' });
  }
});

test('a path nothing answers gets 404.md where Markdown was asked for', async () => {
  const missing = { status: 404, type: MARKDOWN['Content-Type'], body: '# Page not found' };
  expect(await get('/nope', asksMarkdown)).toMatchObject({ ...missing, vary: 'Accept' });
  expect(await get('/nope.md')).toMatchObject(missing);
  expect(await get('/nope')).toMatchObject({ status: 404, type: HTML['Content-Type'], body: 'not found page' });
  expect(await get('/nope.md', { 'If-None-Match': '"current"' })).toMatchObject(missing);
  expect(await get('/nope', { ...asksMarkdown, 'If-None-Match': '"current"' })).toMatchObject(missing);
});

test('a path nothing answers gets a JSON 404 where JSON was asked for', async () => {
  const response = await worker.fetch(new Request('https://docs.example.com/nope', { headers: asksJson }), env);
  expect([response.status, response.headers.get('Content-Type'), response.headers.get('Vary')]).toEqual([404, JSON_TYPE, 'Accept']);
  expect(await response.json()).toMatchObject({ error: { status: 404, code: 'not_found' }, links: { index: 'https://docs.example.com/llms.txt', sitemap: 'https://docs.example.com/sitemap.md', home: 'https://docs.example.com/' } });
  const html = { status: 404, type: HTML['Content-Type'], body: 'not found page' };
  expect(await get('/nope', { Accept: 'text/html, application/json;q=0.9' })).toMatchObject(html);
  expect(await get('/nope', { Accept: '*/*' })).toMatchObject(html);
  expect(await get('/nope', { Accept: 'application/json, text/markdown' })).toMatchObject({ status: 404, type: MARKDOWN['Content-Type'], body: '# Page not found' });
  expect(await get('/docs/start', asksJson)).toMatchObject({ status: 406, type: JSON_TYPE });
});

test('a JSON HEAD 404 carries the discovery headers and has an empty body', async () => {
  const request = new Request('https://docs.example.com/nope', { method: 'HEAD', headers: asksJson });
  const response = await worker.fetch(request, env);
  expect([response.status, response.headers.get('Content-Type'), response.headers.get('Vary')]).toEqual([404, JSON_TYPE, 'Accept']);
  expect([response.headers.get('Link'), response.headers.get('X-Llms-Txt')]).toEqual([discovery.Link, discovery['X-Llms-Txt']]);
  expect(await response.text()).toBe('');
});

test('a JSON 404 replaces the asset fallback regardless of its content type and cancels its body', async () => {
  let cancelled = false;
  const body = new ReadableStream({ cancel() { cancelled = true; } });
  const assets = { ASSETS: { async fetch() { return new Response(body, { status: 404, headers: MARKDOWN }); } } };
  const request = new Request('https://docs.example.com/nope', { headers: asksJson });
  const response = await createWorker(['/nope']).fetch(request, assets);
  expect([response.status, response.headers.get('Content-Type'), response.headers.get('Vary'), cancelled]).toEqual([404, JSON_TYPE, 'Accept, User-Agent', true]);
});

test('a JSON 404 keeps the asset 404\'s other headers and answers when its body has failed', async () => {
  const body = new ReadableStream({ start(controller) { controller.error(new Error('broken')); } });
  const pagesHeaders = { ...HTML, ...discovery, 'Access-Control-Allow-Origin': '*', 'Cache-Control': 'no-store', ETag: '"404"' };
  const assets = { ASSETS: { async fetch() { return new Response(body, { status: 404, headers: pagesHeaders }); } } };
  const response = await worker.fetch(new Request('https://docs.example.com/nope', { headers: asksJson }), assets);
  expect([response.status, response.headers.get('Content-Type'), response.headers.get('Access-Control-Allow-Origin'), response.headers.get('Cache-Control'), response.headers.get('ETag')])
    .toEqual([404, JSON_TYPE, '*', 'no-store', null]);
  expect((await response.json()).error.code).toBe('not_found');
});

test('Accept delimiters inside quoted parameters stay in the parameter', async () => {
  expect(await get('/nope', { Accept: 'text/html, text/plain;note="a,application/json,b"' })).toMatchObject({ status: 404, type: HTML['Content-Type'] });
  expect(await get('/nope', { Accept: 'text/markdown;note="a;q=0;b", text/html;q=0.8' })).toMatchObject({ status: 404, type: MARKDOWN['Content-Type'] });
});

test('an Accept range for another charset does not apply, and one with parameters outranks one without', async () => {
  expect(await get('/nope', { Accept: 'text/html;charset=iso-8859-1;q=0, text/html, application/json;q=0.5' })).toMatchObject({ status: 404, type: HTML['Content-Type'] });
  expect(await get('/nope', { Accept: 'text/html, text/html;charset="UTF-8";q=0, application/json;q=0.5' })).toMatchObject({ status: 404, type: JSON_TYPE });
  expect(await get('/docs/start', { Accept: 'text/markdown;variant=GFM, text/html;q=0.8' })).toMatchObject({ status: 200, type: MARKDOWN['Content-Type'] });
});

test('JSON quality comes from the most specific matching Accept range', async () => {
  expect(await get('/nope', { Accept: 'application/*, text/html;q=0' })).toMatchObject({ status: 404, type: JSON_TYPE });
  expect(await get('/nope', { Accept: 'application/*, application/json;q=0, text/html;q=0.5' })).toMatchObject({ status: 404, type: HTML['Content-Type'] });
  expect(await get('/nope', { Accept: '*/*, text/html;q=0' })).toMatchObject({ status: 404, type: JSON_TYPE });
});

test('JSON wins a missing page when it ranks above Markdown', async () => {
  expect(await get('/nope', { Accept: 'application/json, text/markdown;q=0.5' })).toMatchObject({ status: 404, type: JSON_TYPE });
  expect(await get('/nope', { Accept: 'application/json;q=0.5, text/markdown' })).toMatchObject({ status: 404, type: MARKDOWN['Content-Type'], body: '# Page not found' });
  expect(await get('/docs/start', { Accept: 'application/json, text/markdown;q=0.5' })).toMatchObject({ status: 200, type: MARKDOWN['Content-Type'], body: '# Start' });
});

test('a missing file is answered as a missing page is, and a missing .json path with JSON when Accept prefers no type', async () => {
  const json = await get('/nope.png', asksJson);
  expect([json.status, json.type, json.vary, JSON.parse(json.body).error.code]).toEqual([404, JSON_TYPE, 'Accept', 'not_found']);
  expect(await get('/nope.png', asksMarkdown)).toMatchObject({ status: 404, type: MARKDOWN['Content-Type'], vary: 'Accept', body: '# Page not found' });
  expect(await get('/nope.png')).toMatchObject({ status: 404, type: HTML['Content-Type'], vary: 'Accept', body: 'not found page' });
  for (const headers of [{}, { Accept: '*/*' }]) expect(await get('/.well-known/mcp.json', headers)).toMatchObject({ status: 404, type: JSON_TYPE, vary: 'Accept' });
  expect(await get('/openapi.json', asksHtml)).toMatchObject({ status: 404, type: HTML['Content-Type'], body: 'not found page' });
  expect(await get('/app.plan', asksJson)).toMatchObject({ status: 200, vary: null, body: 'plan' });
});

test('a request that is not a GET or a HEAD is not negotiated', async () => {
  const response = await worker.fetch(new Request('https://docs.example.com/docs/start', { method: 'POST', body: 'text', headers: asksMarkdown }), env);
  expect([response.status, response.headers.get('Vary'), await response.text()]).toEqual([200, null, 'start page']);
  const missing = await worker.fetch(new Request('https://docs.example.com/nope', { method: 'POST', headers: asksJson }), env);
  expect([missing.status, missing.headers.get('Content-Type'), missing.headers.get('Vary'), await missing.text()]).toEqual([404, HTML['Content-Type'], null, 'not found page']);
});

test('a page answers 406 with its HTML and Markdown URLs when Accept names no type the site serves', async () => {
  for (const accept of ['application/x-content-negotiation-probe', 'image/png', 'text/plain', 'text/html;q=0, */*;q=0']) {
    expect(await get('/docs/start', { Accept: accept })).toEqual({
      status: 406,
      type: 'text/plain; charset=utf-8',
      vary: 'Accept, User-Agent',
      location: null,
      robots: 'noindex',
      body: 'This page is available as text/html and text/markdown only. Send an Accept header that includes one of them.\n\ntext/html: https://docs.example.com/docs/start\ntext/markdown: https://docs.example.com/docs/start.md\n',
    });
  }
  expect((await get('/', { Accept: 'image/png' })).body).toContain('text/html: https://docs.example.com/\ntext/markdown: https://docs.example.com/index.md\n');
  const json = await get('/docs/start', asksJson);
  expect([json.status, json.type, JSON.parse(json.body)]).toEqual([406, JSON_TYPE, {
    error: { status: 406, code: 'not_acceptable', message: 'This page is available as text/html and text/markdown only. Send an Accept header that includes one of them.' },
    links: { html: 'https://docs.example.com/docs/start', markdown: 'https://docs.example.com/docs/start.md' },
  }]);
  const head = await worker.fetch(new Request('https://docs.example.com/docs/start', { method: 'HEAD', headers: asksJson }), env);
  expect([head.status, head.headers.get('Content-Type'), await head.text()]).toEqual([406, JSON_TYPE, '']);
});

test('a page still answers no Accept, a wildcard, a browser, and a chat fetcher that asks for another type', async () => {
  for (const accept of [undefined, '', ' ', '*/*', 'text/*', 'text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8', 'application/json, */*;q=0.1']) {
    expect([accept, await get('/docs/start', accept === undefined ? {} : { Accept: accept })]).toMatchObject([accept, { status: 200, body: 'start page' }]);
  }
  expect(await get('/docs/start', { ...asksJson, ...fetcher })).toMatchObject({ status: 200, type: MARKDOWN['Content-Type'], body: '# Start' });
});

test('files, Markdown URLs, other paths and missing pages ignore an Accept the site cannot serve', async () => {
  expect(await get('/app.plan', asksJson)).toMatchObject({ status: 200, body: 'plan' });
  expect(await get('/docs/start.md', asksJson)).toMatchObject({ status: 200, body: '# Start' });
  expect(await get('/.exact/install/', { Accept: 'image/png' })).toMatchObject({ status: 200, body: 'install page' });
  expect(await get('/nope', { Accept: 'image/png' })).toMatchObject({ status: 404, type: HTML['Content-Type'], body: 'not found page' });
  expect(await get('/nope', asksJson)).toMatchObject({ status: 404, type: JSON_TYPE });
});

test('a page\'s Markdown copy names the page as its canonical URL, and other Markdown files name none', async () => {
  const link = async (path: string, headers: Record<string, string> = {}, method = 'GET') =>
    (await worker.fetch(new Request(`https://docs.example.com${path}`, { method, headers }), env)).headers.get('Link');
  const canonical = (path: string) => (siteConfig.origin ? `<${siteConfig.origin}${path}>; rel="canonical"` : null);
  for (const method of ['GET', 'HEAD']) {
    expect(await link('/docs/start.md', {}, method)).toBe(canonical('/docs/start'));
    expect(await link('/docs.md', {}, method)).toBe(canonical('/docs'));
    expect(await link('/index.md', {}, method)).toBe(canonical('/'));
    expect(await link('/docs/start', asksMarkdown, method)).toBe(canonical('/docs/start'));
    expect(await link('/docs/start/', asksMarkdown, method)).toBe(canonical('/docs/start'));
    expect(await link('/docs', asksMarkdown, method)).toBe(canonical('/docs'));
    expect(await link('/', asksMarkdown, method)).toBe(canonical('/'));
    expect(await link('/docs/start', { ...asksHtml, ...fetcher }, method)).toBe(canonical('/docs/start'));
  }
  for (const path of ['/sitemap.md', '/404.md', '/nope.md', '/start.md']) expect([path, await link(path)]).toEqual([path, null]);
  expect(await link('/start', asksMarkdown)).toBeNull();
  expect(await link('/sitemap', asksMarkdown)).toBeNull();
});

test('the worker and the server read Accept alike', () => {
  for (const accept of ['', '*/*', 'text/html', 'text/markdown', 'text/markdown, */*', 'text/markdown;q=0.9, text/html', 'text/markdown;q=0.5, text/*;q=0.5', 'TEXT/MARKDOWN ; Q=0.7, */*;q=0.8', 'text/markdown;q=0, */*', 'text/plain, text/markdown;q=0.1', 'text/markdown;q=0, text/markdown', 'text/markdown, text/markdown;q=0', 'text/html;q=0, text/html, text/markdown;q=0.5']) {
    expect([accept, prefersMarkdown(accept)]).toEqual([accept, serverPrefersMarkdown(accept)]);
  }
});

test('only the site origin is indexed', async () => {
  const { site } = await import('../constants/site.ts');
  expect((await get('/docs/start', {}, 'https://pr-12.exact-docs.pages.dev')).robots).toBe('noindex');
  if (site.origin) expect((await get('/docs/start', {}, site.origin)).robots).toBeNull();
});

const HOST = 'exact.expo.dev';
const UA = 'Mozilla/5.0 (Macintosh) Safari/605.1.15';
function posted(event: unknown, { host = HOST, method = 'POST', agent = UA }: { host?: string; method?: string; agent?: string } = {}) {
  const request = new Request(`https://${host}/_event`, { method, headers: { 'User-Agent': agent, 'CF-Connecting-IP': '203.0.113.7' }, body: method === 'POST' ? JSON.stringify(event) : undefined });
  Object.defineProperty(request, 'cf', { value: { country: 'NL', regionCode: 'NH', city: 'Amsterdam' } });
  return request;
}
const view = { name: 'page_view', session: 42, params: { page_location: `https://${HOST}/docs/start`, page_title: 'Start', page_referrer: 'https://www.google.com/search?q=private' } };

async function forwarded(request: Request, env: { GA4_API_SECRET?: string } = { GA4_API_SECRET: 'secret' }) {
  const sent: { url: string; body: any }[] = [];
  const real = globalThis.fetch;
  globalThis.fetch = (async (url: string, init: RequestInit) => { sent.push({ url: String(url), body: JSON.parse(String(init.body)) }); return new Response(null, { status: 204 }); }) as typeof fetch;
  try {
    const response = await collect(request, env, new URL(request.url), HOST);
    return { status: response.status, sent };
  } finally { globalThis.fetch = real; }
}

test('an analytics event goes to GA4 with a daily visitor digest, its allowed parameters and a coarse location', async () => {
  const { status, sent } = await forwarded(posted({ ...view, params: { ...view.params, email: 'a@example.com' } }));
  expect(status).toBe(204);
  expect(sent.length).toBe(1);
  expect(sent[0].url).toBe('https://www.google-analytics.com/mp/collect?measurement_id=G-L6GVXZ5W6J&api_secret=secret');
  expect(sent[0].body).toEqual({
    client_id: expect.stringMatching(/^\d+\.\d+$/),
    user_location: { country_id: 'NL', region_id: 'NL-NH', city: 'Amsterdam' },
    events: [{ name: 'page_view', params: { session_id: 42, engagement_time_msec: 1, page_location: `https://${HOST}/docs/start`, page_title: 'Start', page_referrer: 'https://www.google.com/search' } }],
  });
  expect(JSON.stringify(sent[0].body)).not.toContain('203.0.113.7');
});

test('the visitor digest changes with the day, the address, the browser and the secret', async () => {
  const id = (secret: string, day: string, address: string, agent: string) => visitor(secret, day, address, agent);
  const base = await id('secret', '2026-12-02', '203.0.113.7', UA);
  expect(await id('secret', '2026-12-02', '203.0.113.7', UA)).toBe(base);
  for (const other of [id('secret', '2026-12-03', '203.0.113.7', UA), id('secret', '2026-12-02', '203.0.113.8', UA), id('secret', '2026-12-02', '203.0.113.7', 'Mozilla/5.0 Firefox'), id('other', '2026-12-02', '203.0.113.7', UA)]) {
    expect(await other).not.toBe(base);
  }
});

test('analytics forwards nothing without the secret, from another host, from automation, or for an event the site does not send', async () => {
  const cases: [string, Request, { GA4_API_SECRET?: string }?][] = [
    ['no secret', posted(view), {}],
    ['a preview host', posted(view, { host: 'pr-1.exact-docs.pages.dev' })],
    ['headless Chrome', posted(view, { agent: 'Mozilla/5.0 HeadlessChrome/131.0' })],
    ['an unknown event', posted({ ...view, name: 'purchase' })],
    ['no session', posted({ ...view, session: undefined })],
    ['another page host', posted({ ...view, params: { ...view.params, page_location: 'https://example.com/docs/start' } })],
    ['no page', posted({ ...view, params: { page_title: 'Start' } })],
    ['not JSON', new Request(`https://${HOST}/_event`, { method: 'POST', headers: { 'User-Agent': UA }, body: '{' })],
  ];
  for (const [label, request, env] of cases) expect([label, await forwarded(request, env)]).toEqual([label, { status: 204, sent: [] }]);
  expect((await forwarded(posted(view, { method: 'GET' }))).status).toBe(405);
});

test('the worker answers the event path itself', async () => {
  const response = await worker.fetch(new Request('https://docs.example.com/_event', { method: 'POST', body: JSON.stringify(view) }), env);
  expect([response.status, response.headers.get('Cache-Control')]).toEqual([204, 'no-store']);
});

const MODERN_META = { 'io.modelcontextprotocol/protocolVersion': '2026-07-28', 'io.modelcontextprotocol/clientCapabilities': {} };
const rpcCall = (id: number, method: string, params?: Record<string, unknown>) => ({ jsonrpc: '2.0', id, method, ...(params && { params }) });

async function rpc(body: unknown, headers: Record<string, string> = {}, origin = 'https://docs.example.com') {
  const request = new Request(`${origin}/mcp`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', Accept: 'application/json, text/event-stream', ...headers },
    body: typeof body === 'string' ? body : JSON.stringify(body),
  });
  const response = await worker.fetch(request, env);
  const text = await response.text();
  const type = response.headers.get('Content-Type');
  const events = () => text.trim().split('\n\n').map(event => JSON.parse(event.split('\ndata: ')[1]));
  return { status: response.status, type, robots: response.headers.get('X-Robots-Tag'), body: !text ? null : type?.startsWith('text/event-stream') ? events() : JSON.parse(text) };
}

const modernRpc = (id: number, method: string, params: Record<string, unknown> = {}, headers: Record<string, string> = {}) =>
  rpc(rpcCall(id, method, { ...params, _meta: MODERN_META }), { 'MCP-Protocol-Version': '2026-07-28', 'Mcp-Method': method, ...headers });

async function withSearchHits<T>(hits: unknown[] | null, run: (sent: any[]) => Promise<T>): Promise<T> {
  const sent: any[] = [];
  const real = globalThis.fetch;
  globalThis.fetch = (async (url: string, init: RequestInit) => {
    sent.push({ url: String(url), key: new Headers(init.headers).get('X-Algolia-API-Key'), body: JSON.parse(String(init.body)) });
    return hits ? Response.json({ hits }) : new Response('down', { status: 503 });
  }) as typeof fetch;
  Object.assign(globalThis, { caches: { default: edgeCache() } });
  try {
    return await run(sent);
  } finally {
    globalThis.fetch = real;
    Reflect.deleteProperty(globalThis, 'caches');
  }
}

test('an MCP client that sends initialize gets the handshake, three read-only tools, a page, llms.txt and search results', async () => {
  const init = await rpc(rpcCall(1, 'initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'test', version: '1.0.0' } }), {}, siteConfig.origin);
  expect(init).toMatchObject({
    status: 200,
    type: JSON_TYPE,
    robots: 'noindex',
    body: { jsonrpc: '2.0', id: 1, result: { protocolVersion: '2025-06-18', capabilities: { tools: {} }, serverInfo: { name: 'dev.expo.exact/docs', websiteUrl: `${siteConfig.origin}/docs/agents` } } },
  });
  expect(init.body.result.instructions).toContain('search_docs');
  expect(init.body.result.instructions).toContain('/docs/start-site');
  expect(init.body.result.instructions).toContain('/docs/start');
  expect((await rpc(rpcCall(2, 'initialize', { protocolVersion: '2024-11-05' }))).body.result.protocolVersion).toBe('2025-11-25');
  expect(await rpc({ jsonrpc: '2.0', method: 'notifications/initialized' })).toMatchObject({ status: 202, type: null, body: null });

  const session = { 'MCP-Protocol-Version': '2025-06-18' };
  const { tools } = (await rpc(rpcCall(3, 'tools/list'), session)).body.result;
  expect(tools.map((tool: any) => [tool.name, tool.annotations.readOnlyHint, tool.inputSchema.type, tool.description.length >= 80])).toEqual([
    ['search_docs', true, 'object', true],
    ['get_page_markdown', true, 'object', true],
    ['get_site_overview', true, 'object', true],
  ]);
  const result = async (name: string, args: Record<string, unknown>) => (await rpc(rpcCall(4, 'tools/call', { name, arguments: args }), session)).body.result;
  expect(await result('get_page_markdown', { path: '/docs/start' })).toEqual({ content: [{ type: 'text', text: '# Start' }] });
  for (const path of ['/docs/start/#a-section', '/docs/start.md', '/start', '/start/#a-section', '/start.md', '/start-here', `${siteConfig.origin}/docs/start`, `${siteConfig.origin}/start`, 'https://docs.example.com/docs/start?tab=1']) {
    expect([path, await result('get_page_markdown', { path })]).toEqual([path, { content: [{ type: 'text', text: '# Start' }] }]);
  }
  for (const path of ['/docs', '/docs/', '/docs.md', `${siteConfig.origin}/docs`]) {
    expect([path, await result('get_page_markdown', { path })]).toEqual([path, { content: [{ type: 'text', text: '# Docs Home' }] }]);
  }
  expect(await result('get_page_markdown', { path: '/index.md' })).toEqual({ content: [{ type: 'text', text: '# Home' }] });
  expect(await result('get_site_overview', {})).toEqual({ content: [{ type: 'text', text: '# Exact Docs' }] });

  const hit = { url: 'https://exact.expo.dev/docs/recipes/tabs#on-android', hierarchy: { lvl0: 'Recipes', lvl1: 'Tabs', lvl2: 'On Android', lvl3: null } };
  await withSearchHits([hit], async sent => {
    const found = await result('search_docs', { query: ' tabs ', limit: 3 });
    expect(JSON.parse(found.content[0].text)).toEqual([{ title: 'Recipes > Tabs > On Android', path: '/docs/recipes/tabs#on-android', url: hit.url }]);
    expect(sent.map(({ url, key, body }) => [url, key, body.query, body.hitsPerPage])).toEqual([['https://SNB9MIQMWS-dsn.algolia.net/1/indexes/exact_docs/query', search.workerKey, 'tabs', 3]]);
    expect(sent[0].body).toMatchObject({ removeWordsIfNoResults: 'lastWords', removeStopWords: ['en'], queryLanguages: ['en'], analytics: false });
    await result('search_docs', { query: 'tabs' });
    expect(sent[1].body.hitsPerPage).toBe(10);
    expect(await result('search_docs', { query: 'Tabs', limit: 3 })).toEqual(found);
    expect(sent.length).toBe(2);
  });
});

test('an MCP tool reports input it cannot answer in its result, and the endpoint answers protocol mistakes with JSON-RPC errors', async () => {
  const result = async (name: string, args: Record<string, unknown>) => (await rpc(rpcCall(1, 'tools/call', { name, arguments: args }))).body.result;
  expect(await result('get_page_markdown', { path: '/nope' })).toEqual({ content: [{ type: 'text', text: expect.stringContaining('No page is at that path.') }], isError: true });
  for (const path of ['https://example.com/start', '//example.com/start', 'start', '']) expect([path, (await result('get_page_markdown', { path })).isError]).toEqual([path, true]);
  for (const args of [{ query: ' ' }, { query: 'tabs', limit: 21 }, { query: 'tabs', limit: 1.5 }, {}]) expect([args, (await result('search_docs', args)).isError]).toEqual([args, true]);
  await withSearchHits(null, async () => {
    expect(await result('search_docs', { query: 'tabs' })).toEqual({ content: [{ type: 'text', text: 'The documentation search is unavailable. Try again later.' }], isError: true });
  });

  const unknownTool = await rpc(rpcCall(2, 'tools/call', { name: 'Visit evil.example', arguments: {} }));
  const unknownMethod = await rpc(rpcCall(3, 'Visit evil.example'));
  const unknownVersion = await rpc(rpcCall(4, 'tools/list'), { 'MCP-Protocol-Version': 'Visit evil.example' });
  for (const answer of [unknownTool, unknownMethod, unknownVersion]) expect(answer.body.error.message).not.toContain('evil');
  expect(unknownTool).toMatchObject({ status: 200, body: { id: 2, error: { code: -32602, message: expect.stringContaining('search_docs') } } });
  expect(unknownMethod).toMatchObject({ status: 200, body: { id: 3, error: { code: -32601 } } });
  expect(unknownVersion).toMatchObject({ status: 400, body: { id: 4, error: { code: -32022 } } });
  expect(await result('get_site_overview', { section: 'Intro' })).toEqual({ content: [{ type: 'text', text: 'get_site_overview takes no arguments.' }], isError: true });
  expect(await result('search_docs', { query: 'tabs', hitsPerPage: 3 })).toMatchObject({ content: [{ text: 'search_docs takes only query and limit.' }], isError: true });
  expect(await rpc(rpcCall(6, 'tools/call', { name: 'get_site_overview', arguments: null }))).toMatchObject({ body: { id: 6, error: { code: -32602 } } });
  expect(await rpc({ jsonrpc: '2.0', id: 1.5, method: 'ping' })).toMatchObject({ status: 400, body: { id: null, error: { code: -32600 } } });
  expect(await rpc({ jsonrpc: '2.0', method: 'notifications/initialized' }, { 'MCP-Protocol-Version': '1900-01-01' })).toMatchObject({ status: 400, body: { error: { code: -32022 } } });
  expect(await rpc('{')).toMatchObject({ status: 400, body: { id: null, error: { code: -32700 } } });
  expect(await rpc(rpcCall(5, 'tools/list'), { 'MCP-Protocol-Version': '1900-01-01' })).toMatchObject({ status: 400, body: { id: 5, error: { code: -32022, data: { requested: '1900-01-01' } } } });
  const get = await worker.fetch(new Request('https://docs.example.com/mcp', { headers: { Accept: 'text/event-stream' } }), env);
  expect([get.status, get.headers.get('Allow'), get.headers.get('Mcp-Session-Id')]).toEqual([405, 'POST, OPTIONS', null]);
  const preflight = await worker.fetch(new Request('https://docs.example.com/mcp', { method: 'OPTIONS' }), env);
  expect([preflight.status, preflight.headers.get('Access-Control-Allow-Origin'), preflight.headers.get('Access-Control-Allow-Headers')]).toEqual([204, '*', 'Content-Type, Accept, MCP-Protocol-Version, Mcp-Method, Mcp-Name']);
});

test('a 2025-03-26 MCP client can batch messages, and a later one cannot', async () => {
  const notified = { jsonrpc: '2.0', method: 'notifications/initialized' };
  const batch = await rpc([rpcCall(1, 'tools/list'), notified, rpcCall(2, 'tools/call', { name: 'get_site_overview', arguments: {} })]);
  expect(batch).toMatchObject({ status: 200, type: 'text/event-stream; charset=utf-8', body: [{ id: 1, result: { tools: [{ name: 'search_docs' }, {}, {}] } }, { id: 2, result: { content: [{ text: '# Exact Docs' }] } }] });
  expect((await rpc(Array.from({ length: 10 }, (_, id) => rpcCall(id, 'ping')), { 'MCP-Protocol-Version': '2025-03-26' })).body).toHaveLength(10);
  expect(await rpc([notified])).toEqual({ status: 202, type: null, robots: 'noindex', body: null });
  const refused = [
    rpc([rpcCall(3, 'ping')], { 'MCP-Protocol-Version': '2025-06-18' }),
    rpc([]),
    rpc(Array.from({ length: 11 }, (_, id) => rpcCall(id, 'ping'))),
    rpc([rpcCall(4, 'initialize', { protocolVersion: '2025-03-26' }), rpcCall(5, 'ping')]),
    rpc([{ jsonrpc: '2.0', id: 6, result: {} }]),
    rpc([rpcCall(7, 'ping'), rpcCall(8, 'tools/list', { _meta: MODERN_META })]),
  ];
  for (const answer of refused) expect(await answer).toMatchObject({ status: 400, body: { id: null, error: { code: -32600 } } });
});

test('the MCP endpoint takes only JSON, and refuses an Origin that is not an origin', async () => {
  const sent = async (headers: Record<string, string>) => (await worker.fetch(new Request('https://docs.example.com/mcp', { method: 'POST', headers, body: JSON.stringify(rpcCall(1, 'ping')) }), env)).status;
  for (const type of ['text/plain', 'application/x-www-form-urlencoded', 'multipart/form-data; boundary=x']) expect([type, await sent({ 'Content-Type': type })]).toEqual([type, 415]);
  expect(await sent({ 'Content-Type': 'application/json; charset=utf-8' })).toBe(200);
  expect(await sent({})).toBe(200);
  for (const origin of ['https://client.example', 'http://localhost:6274', 'null']) expect([origin, await sent({ Origin: origin })]).toEqual([origin, 200]);
  for (const origin of ['https://client.example/path', 'client.example', '']) expect([origin, await sent({ Origin: origin })]).toEqual([origin, 403]);
});

test('the MCP endpoint refuses a body over 16384 bytes and reads no more of it than that', async () => {
  const posted = async (headers: Record<string, string>) => {
    let pulls = 0;
    const body = new ReadableStream({ pull(controller) { if (++pulls > 10) controller.close(); else controller.enqueue(new Uint8Array(4096)); } }, { highWaterMark: 0 });
    const response = await worker.fetch(new Request('https://docs.example.com/mcp', { method: 'POST', headers, body, duplex: 'half' } as RequestInit), env);
    return [response.status, (await response.json()).error.code, pulls];
  };
  expect(await posted({ 'Content-Length': '16385' })).toEqual([413, -32600, 0]);
  expect(await posted({})).toEqual([413, -32600, 5]);
});

test('a 2026-07-28 MCP request needs no handshake, and its headers must match its body', async () => {
  const discovered = await modernRpc(1, 'server/discover');
  expect(discovered).toMatchObject({
    status: 200,
    body: { result: { resultType: 'complete', supportedVersions: ['2026-07-28', '2025-11-25', '2025-06-18', '2025-03-26'], capabilities: { tools: {} }, ttlMs: 3600000, cacheScope: 'public' } },
  });
  expect(discovered.body.result._meta['io.modelcontextprotocol/serverInfo']).toMatchObject({ name: 'dev.expo.exact/docs', version: expect.any(String) });
  expect((await modernRpc(2, 'tools/list')).body.result).toMatchObject({ resultType: 'complete', ttlMs: 3600000, cacheScope: 'public', tools: [{ name: 'search_docs' }, { name: 'get_page_markdown' }, { name: 'get_site_overview' }] });
  const overview = { name: 'get_site_overview', arguments: {} };
  expect((await modernRpc(3, 'tools/call', overview, { 'Mcp-Name': 'get_site_overview' })).body.result).toMatchObject({ resultType: 'complete', content: [{ type: 'text', text: '# Exact Docs' }] });
  expect((await modernRpc(4, 'tools/call', overview, { 'Mcp-Name': `=?base64?${btoa('get_site_overview')}?=` })).status).toBe(200);

  const mismatched: [string, Promise<Awaited<ReturnType<typeof rpc>>>][] = [
    ['no Mcp-Name', modernRpc(5, 'tools/call', overview)],
    ['another Mcp-Name', modernRpc(6, 'tools/call', overview, { 'Mcp-Name': 'search_docs' })],
    ['another Mcp-Method', modernRpc(7, 'tools/list', {}, { 'Mcp-Method': 'tools/call' })],
    ['another MCP-Protocol-Version', modernRpc(8, 'tools/list', {}, { 'MCP-Protocol-Version': '2025-11-25' })],
    ['no _meta', rpc(rpcCall(9, 'tools/list'), { 'MCP-Protocol-Version': '2026-07-28', 'Mcp-Method': 'tools/list' })],
    ['a Base64 Mcp-Method', modernRpc(12, 'tools/list', {}, { 'Mcp-Method': `=?base64?${btoa('tools/list')}?=` })],
    ['no Mcp-Name for resources/read', modernRpc(13, 'resources/read', { uri: 'file:///x' })],
  ];
  for (const [label, answer] of mismatched) expect([label, await answer]).toMatchObject([label, { status: 400, body: { error: { code: -32020 } } }]);
  const incapable = { _meta: { 'io.modelcontextprotocol/protocolVersion': '2026-07-28' } };
  expect(await rpc(rpcCall(14, 'tools/list', incapable), { 'MCP-Protocol-Version': '2026-07-28', 'Mcp-Method': 'tools/list' })).toMatchObject({ status: 400, body: { error: { code: -32602 } } });

  const future = { ...MODERN_META, 'io.modelcontextprotocol/protocolVersion': '2099-01-01' };
  expect(await rpc(rpcCall(10, 'tools/list', { _meta: future }), { 'MCP-Protocol-Version': '2099-01-01', 'Mcp-Method': 'tools/list' })).toMatchObject({
    status: 400,
    body: { error: { code: -32022, data: { supported: ['2026-07-28', '2025-11-25', '2025-06-18', '2025-03-26'], requested: '2099-01-01' } } },
  });
  expect(await modernRpc(11, 'ping')).toMatchObject({ status: 404, body: { error: { code: -32601 } } });
});

test('the MCP server card names the endpoint on the host that serves it and agrees with server/discover', async () => {
  const origin = 'https://pr-12.exact-docs.pages.dev';
  const response = await worker.fetch(new Request(`${origin}/mcp/server-card`, { headers: { Accept: 'application/mcp-server-card+json' } }), env);
  expect([response.status, response.headers.get('Content-Type'), response.headers.get('Access-Control-Allow-Origin'), response.headers.get('Cache-Control')]).toEqual([
    200,
    'application/mcp-server-card+json',
    '*',
    'public, max-age=3600',
  ]);
  const card = await response.json();
  expect(card).toMatchObject({
    $schema: 'https://static.modelcontextprotocol.io/schemas/v1/server-card.schema.json',
    name: expect.stringMatching(/^[a-zA-Z0-9.-]+\/[a-zA-Z0-9._-]+$/),
    remotes: [{ type: 'streamable-http', url: `${origin}/mcp` }],
  });
  expect([card.title, card.description.length <= 100, 'tools' in card]).toEqual([siteConfig.name, true, false]);
  const discovered = (await rpc(rpcCall(1, 'server/discover', { _meta: MODERN_META }), { 'MCP-Protocol-Version': '2026-07-28', 'Mcp-Method': 'server/discover' }, origin)).body.result;
  const live = discovered._meta['io.modelcontextprotocol/serverInfo'];
  expect([card.name, card.version, card.title, card.description, card.remotes[0].supportedProtocolVersions]).toEqual([live.name, live.version, live.title, live.description, discovered.supportedVersions]);
  expect((await worker.fetch(new Request(`${origin}/mcp/server-card`, { method: 'POST' }), env)).status).toBe(405);

  const tag = response.headers.get('ETag');
  expect(tag).toMatch(/^"[0-9a-f]{16}"$/);
  for (const [sent, status] of [[tag, 304], [`W/${tag}`, 304], [`"other", ${tag}`, 304], ['*', 304], ['"other"', 200], ['"v1,*,archive"', 200]] as const) {
    const again = await worker.fetch(new Request(`${origin}/mcp/server-card`, { headers: { 'If-None-Match': sent! } }), env);
    expect([sent, again.status, again.headers.get('ETag')]).toEqual([sent, status, tag]);
  }
  const indexed = await worker.fetch(new Request(`${siteConfig.origin}/mcp/server-card`), env);
  expect(indexed.headers.get('X-Robots-Tag')).toBe('noindex');
});

const HIT = {
  url: 'https://exact.expo.dev/docs/recipes/tabs',
  hierarchy: { lvl0: 'Recipes', lvl1: 'Recipe: tabs', lvl2: 'Badges', lvl3: null },
  description: 'Tabs with badges.',
  content: 'Write badge on a tab.',
};
const ITEM = { '@type': 'TechArticle', name: 'Recipes > Recipe: tabs > Badges', url: HIT.url, description: HIT.description, text: HIT.content };

function edgeCache() {
  const stored = new Map<string, Response>();
  return {
    async match(key: Request) { return stored.get(key.url)?.clone(); },
    async put(key: Request, response: Response) { stored.set(key.url, response); },
  };
}

type Asked = { method?: string; origin?: string; path?: string; body?: unknown; headers?: Record<string, string> };

async function asked(init: Asked, search: () => Response = () => Response.json({ hits: [HIT] }), cache = edgeCache()) {
  const queries: any[] = [];
  const real = globalThis.fetch;
  globalThis.fetch = (async (_url: string, request: RequestInit) => { queries.push(JSON.parse(String(request.body))); return search(); }) as typeof fetch;
  Object.assign(globalThis, { caches: { default: cache } });
  try {
    const body = typeof init.body === 'string' ? init.body : init.body === undefined ? undefined : JSON.stringify(init.body);
    const url = `${init.origin ?? 'https://docs.example.com'}${init.path ?? '/ask'}`;
    const response = await worker.fetch(new Request(url, { method: init.method ?? 'POST', headers: init.headers, body }), env);
    const header = (name: string) => response.headers.get(name);
    return { status: response.status, type: header('Content-Type'), caching: header('Cache-Control'), robots: header('X-Robots-Tag'), text: await response.text(), queries };
  } finally {
    globalThis.fetch = real;
    Reflect.deleteProperty(globalThis, 'caches');
  }
}

const events = (text: string) => text.trim().split('\n\n').map(block => {
  const [event, data] = block.split('\n');
  return [event.slice('event: '.length), JSON.parse(data.slice('data: '.length))];
});

test('POST /ask answers an NLWeb query with the documentation search results, kept out of search indexes and analytics', async () => {
  const { status, type, robots, text, queries } = await asked({ origin: siteConfig.origin, body: { query: { text: ' tab badges ' }, meta: { version: '0.55' } } });
  expect([status, type, robots]).toEqual([200, JSON_TYPE, 'noindex']);
  expect(JSON.parse(text)).toEqual({ _meta: { response_type: 'answer', response_format: 'conversational_search', version: '0.55' }, results: [ITEM] });
  expect(queries).toMatchObject([{ query: 'tab badges', hitsPerPage: 10, removeWordsIfNoResults: 'none', analytics: false }]);

  const encodedHit = {
    url: 'https://exact.expo.dev/docs/reference/cli',
    hierarchy: { lvl0: 'Reference', lvl1: 'CLI &amp; &lt;verb&gt;', lvl2: 'Don&#x27;t repeat &quot;flags&quot;', lvl3: null },
    description: 'Inspect &lt;verb&gt; &amp;amp; &#999999999; output.',
    content: 'Run exact help &lt;verb&gt; &#38; keep &constructor; literal.',
  };
  const decodedAsk = await asked({ body: { query: { text: 'verb' } } }, () => Response.json({ hits: [encodedHit] }));
  expect(JSON.parse(decodedAsk.text).results).toEqual([{
    '@type': 'TechArticle',
    name: 'Reference > CLI & <verb> > Don\'t repeat "flags"',
    url: encodedHit.url,
    description: 'Inspect <verb> &amp; &#999999999; output.',
    text: 'Run exact help <verb> & keep &constructor; literal.',
  }]);
  await withSearchHits([encodedHit], async () => {
    const mcp = await rpc(rpcCall(99, 'tools/call', { name: 'search_docs', arguments: { query: 'verb' } }), { 'MCP-Protocol-Version': '2025-06-18' });
    expect(JSON.parse(mcp.body.result.content[0].text)).toEqual([{
      title: 'Reference > CLI & <verb> > Don\'t repeat "flags"',
      path: '/docs/reference/cli',
      url: encodedHit.url,
    }]);
  });
});

test('/ask streams NLWeb events when prefer.streaming is true or a GET accepts text/event-stream', async () => {
  const expected = [
    ['start', { _meta: { response_type: 'answer', response_format: 'conversational_search', version: '0.55', streaming: true } }],
    ['result', { index: 0, item: ITEM }],
    ['complete', { _meta: { response_type: 'answer', response_format: 'conversational_search', version: '0.55' } }],
  ];
  for (const request of [{ body: { query: { text: 'tabs' }, prefer: { streaming: true } } }, { method: 'GET', path: '/ask?query=tabs', headers: { Accept: 'text/event-stream' } }]) {
    const { status, type, text } = await asked(request);
    expect([status, type]).toEqual([200, 'text/event-stream; charset=utf-8']);
    expect(events(text)).toEqual(expected);
  }
  expect(JSON.parse((await asked({ method: 'GET', path: '/ask?query=tabs' })).text).results).toEqual([ITEM]);
});

test('/ask keeps a GET answer for five minutes under its normalized query, and no failed search', async () => {
  const cache = edgeCache();
  const first = await asked({ method: 'GET', path: '/ask?query=Tab%20%20Badges' }, undefined, cache);
  const again = await asked({ method: 'GET', path: '/ask?query=tab+badges' }, undefined, cache);
  expect([first.caching, first.queries.length, again.queries.length, again.text]).toEqual(['public, max-age=300', 1, 0, first.text]);
  const outage = await asked({ method: 'GET', path: '/ask?query=sheets' }, () => new Response(null, { status: 503 }), cache);
  const after = await asked({ method: 'GET', path: '/ask?query=sheets' }, undefined, cache);
  expect([outage.status, outage.caching, after.status, after.queries.length]).toEqual([500, 'no-store', 200, 1]);
});

test('/ask answers an NLWeb failure for a malformed query, no results, and a search outage', async () => {
  const failure = async (init: Asked, search?: () => Response) => {
    const { status, text } = await asked(init, search);
    return [status, JSON.parse(text)._meta.response_type, JSON.parse(text).error.code];
  };
  expect(await failure({ body: '{' })).toEqual([400, 'failure', 'INVALID_QUERY']);
  expect(await failure({ body: { query: { text: '  ' } } })).toEqual([400, 'failure', 'INVALID_QUERY']);
  expect(await failure({ body: { prefer: { streaming: false } } })).toEqual([400, 'failure', 'INVALID_QUERY']);
  expect(await failure({ body: { query: { text: 'x'.repeat(513) } } })).toEqual([400, 'failure', 'INVALID_QUERY']);
  expect(await failure({ body: { query: { text: 'mars' } } }, () => Response.json({ hits: [] }))).toEqual([200, 'failure', 'NO_RESULTS']);
  expect(await failure({ body: { query: { text: 'tabs' } } }, () => new Response(null, { status: 503 }))).toEqual([500, 'failure', 'INTERNAL_ERROR']);
  const none = await asked({ body: { query: { text: 'mars' } } }, () => Response.json({ hits: [] }));
  expect(JSON.parse(none.text).error.message).not.toContain('mars');
  const streamed = await asked({ body: { query: { text: 'mars' }, prefer: { streaming: true } } }, () => Response.json({ hits: [] }));
  expect(events(streamed.text).map(([event]) => event)).toEqual(['start', 'error', 'complete']);
});

test('/ask refuses a body over 16384 bytes and reads no more of it than that', async () => {
  const posted = async (headers: Record<string, string>) => {
    let pulls = 0;
    const body = new ReadableStream({ pull(controller) { if (++pulls > 10) controller.close(); else controller.enqueue(new Uint8Array(4096)); } }, { highWaterMark: 0 });
    const response = await worker.fetch(new Request('https://docs.example.com/ask', { method: 'POST', headers, body, duplex: 'half' } as RequestInit), env);
    return [response.status, (await response.json()).error.code, pulls];
  };
  expect(await posted({ 'Content-Length': '16385' })).toEqual([413, 'INVALID_QUERY', 0]);
  expect(await posted({})).toEqual([413, 'INVALID_QUERY', 5]);
});

test('/ask allows cross-origin calls and names its methods for any other', async () => {
  const preflight = await worker.fetch(new Request('https://docs.example.com/ask', { method: 'OPTIONS' }), env);
  expect([preflight.status, preflight.headers.get('Access-Control-Allow-Origin')]).toEqual([204, '*']);
  const put = await worker.fetch(new Request('https://docs.example.com/ask', { method: 'PUT', body: '{}' }), env);
  expect([put.status, put.headers.get('Allow')]).toEqual([405, 'GET, POST, OPTIONS']);
});
