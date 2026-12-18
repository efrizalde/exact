import { site } from '../constants/site.ts';
import { type AnalyticsEnv, collect, EVENT_PATH } from './analytics.ts';
import { ask, ASK_PATH } from './ask.ts';
import { MCP_PATH, SERVER_CARD_PATH, serveMcp, serveServerCard } from './mcp.ts';

// The Pages worker (dist.pages/_worker.js, which tools/pages.ts bundles from this file with the build's page
// paths). It serves a page's Markdown when requested, and also offers it at the page's own path to a chat
// fetcher. A missing page or file can return 404.md or a JSON 404. It forwards the events assets/analytics.js
// posts (analytics.ts). _routes.json keeps the site's other files away from it.

export type Env = AnalyticsEnv & { ASSETS: { fetch(request: Request): Promise<Response> } };

const HOST = site.origin && new URL(site.origin).host;
const MARKDOWN = 'text/markdown; charset=utf-8';
const JSON_TYPE = 'application/json; charset=utf-8';
const PLAIN = 'text/plain; charset=utf-8';
const UTF8 = 'charset=utf-8';
// Product names and versions are HTTP tokens (RFC 9110 §§5.6.2, 10.1.5).
const AI_USER_AGENTS = /(?<![\w!#$%&'*+.^`|~/-])(?:ChatGPT-User|Claude-User|Perplexity-User)(?![\w!#$%&'*+.^`|~-])/i;

function preferences(accept: string) {
  // As in tools/browser/origin.mjs, quoted parameters can contain escaped quotes and delimiters.
  const ranges: string[][][] = [[[]]];
  let quoted = false;
  for (let i = 0; i < accept.length; i++) {
    const c = accept[i], range = ranges.at(-1)!, param = range.at(-1)!;
    if (quoted && c === '\\') { param.push(c, accept[++i] ?? ''); continue; }
    if (c === '"') quoted = !quoted;
    if (!quoted && c === ',') { ranges.push([[]]); continue; }
    if (!quoted && c === ';') { range.push([]); continue; }
    param.push(c);
  }
  const parsed = ranges.map(range => {
    const [type, ...params] = range.map(part => part.join('').trim().toLowerCase());
    const weight = params.findIndex(param => param.startsWith('q='));
    const q = weight < 0 ? 1 : Math.max(0, Math.min(1, Number(params[weight].slice(2)) || 0));
    return { type, params: (weight < 0 ? params : params.slice(0, weight)).map(param => param.replace(/="(.*)"$/, '=$1')), q };
  });
  const quality = (...types: string[]) => parsed
    .filter(range => types.includes(range.type) && range.params.every(param => !param.startsWith('charset=') || param === UTF8))
    .sort((a, b) => types.indexOf(a.type) - types.indexOf(b.type) || b.params.length - a.params.length)[0]?.q;
  // Use the most specific matching range (RFC 9110 §12.5.1). Markdown requires an explicit range.
  const html = quality('text/html', 'text/*', '*/*') ?? 0;
  const markdown = quality('text/markdown') ?? 0;
  const jsonRange = quality('application/json', 'application/*');
  const json = jsonRange ?? quality('*/*') ?? 0;
  return {
    markdown: markdown > 0 && markdown >= html,
    // HTML wins a tie when the client accepts JSON through */* alone.
    json: json > 0 && json > markdown && (jsonRange === undefined ? json > html : json >= html),
    servable: html > 0 || markdown > 0,
  };
}

export const prefersMarkdown = (accept: string) => preferences(accept).markdown;

function withHeaders(response: Response, status: number, headers: Record<string, string>): Response {
  const out = new Response(response.body, { status, headers: response.headers });
  for (const [name, value] of Object.entries(headers)) name === 'Vary' ? out.headers.append(name, value) : out.headers.set(name, value);
  return out;
}

// Keep what Pages and _headers add to every answer (CORS, caching, discovery); only the body is new.
async function withBody(page: Response, request: Request, status: number, type: string, body: string, vary: string): Promise<Response> {
  const headers = new Headers(page.headers);
  for (const name of ['Content-Length', 'Content-Encoding', 'ETag', 'Last-Modified']) headers.delete(name);
  headers.set('Content-Type', type);
  headers.append('Vary', vary);
  // A body that already failed has nothing left to release.
  await page.body?.cancel().catch(() => {});
  return new Response(request.method === 'HEAD' ? null : body, { status, headers });
}

async function answer(request: Request, env: Env, url: URL, paths: ReadonlySet<string>): Promise<Response> {
  const canonical = paths.has(url.pathname);
  const asset = (pathname: string) => {
    const next = new URL(url);
    next.pathname = pathname;
    return env.ASSETS.fetch(new Request(next, request));
  };
  // 404.md is asked for without the request's headers: its conditions are about the path it named.
  const missing = async (headers: Record<string, string>) =>
    withHeaders(await env.ASSETS.fetch(new Request(new URL('/404.md', url), { method: request.method })), 404, { 'Content-Type': MARKDOWN, ...headers });

  const markdownResponse = (response: Response, path: string, vary?: string): Response => {
    const page = path === '/index.md' ? '/' : path.slice(0, -'.md'.length);
    const link = response.ok && site.origin && paths.has(page);
    if (!link && !vary) return response;
    const copy = new Response(response.body, response);
    if (link) copy.headers.append('Link', `<${site.origin}${page}>; rel="canonical"`);
    if (vary) copy.headers.append('Vary', vary);
    return copy;
  };
  if (request.method !== 'GET' && request.method !== 'HEAD') return env.ASSETS.fetch(request);
  if (url.pathname.endsWith('.md')) {
    const file = await env.ASSETS.fetch(request);
    if (file.status === 404) {
      await file.body?.cancel().catch(() => {});
      return missing({});
    }
    return markdownResponse(file, url.pathname);
  }
  // A page's path has no extension. A file's answer does not depend on Accept, but a missing file is answered
  // as a missing page is, and a missing .json path with JSON when Accept names no type.
  const file = /\.[^/]+$/.test(url.pathname);
  const vary = { Vary: canonical ? 'Accept, User-Agent' : 'Accept' };
  const accept = request.headers.get('Accept') ?? '';
  const { markdown: asked, json, servable } = preferences(accept);
  const wantsJson = json || (url.pathname.endsWith('.json') && /^\s*(\*\/\*)?\s*$/.test(accept));
  const offered = canonical && !asked && AI_USER_AGENTS.test(request.headers.get('User-Agent') ?? '');
  const markdownPath = `${url.pathname.replace(/\/+$/, '') || '/index'}.md`;
  if (!file && (asked || offered)) {
    const markdown = await asset(markdownPath);
    if (markdown.ok || markdown.status === 304 || (markdown.status >= 300 && markdown.status < 400 && markdown.headers.has('Location'))) {
      return markdownResponse(markdown, markdownPath, vary.Vary);
    }
    await markdown.body?.cancel().catch(() => {});
  }
  const page = await env.ASSETS.fetch(request);
  if (file && page.status !== 404) return page;
  if (canonical && page.status !== 404 && !offered && !servable && accept.trim()) {
    const links = { html: `${url.origin}${url.pathname}`, markdown: `${url.origin}${markdownPath}` };
    const message = 'This page is available as text/html and text/markdown only. Send an Accept header that includes one of them.';
    return wantsJson
      ? withBody(page, request, 406, JSON_TYPE, JSON.stringify({ error: { status: 406, code: 'not_acceptable', message }, links }), vary.Vary)
      : withBody(page, request, 406, PLAIN, `${message}\n\ntext/html: ${links.html}\ntext/markdown: ${links.markdown}\n`, vary.Vary);
  }
  if (page.status === 404) {
    if (wantsJson) {
      const body = {
        error: { status: 404, code: 'not_found', message: 'No documentation page exists at this path. Find a valid path in the documentation index or the sitemap.' },
        links: { index: `${url.origin}/llms.txt`, sitemap: `${url.origin}/sitemap.md`, home: `${url.origin}/` },
      };
      return withBody(page, request, 404, JSON_TYPE, JSON.stringify(body), vary.Vary);
    }
    if (asked) return missing(vary);
  }
  return withHeaders(page, page.status, vary);
}

export default function createWorker(pagePaths: readonly string[], archivedIds: readonly string[] = []) {
  const paths = new Set(pagePaths);
  const isArchived = (pathname: string) =>
    archivedIds.some(id => pathname === `/docs/${id}` || pathname === `/docs/${id}.md` || pathname.startsWith(`/docs/${id}/`));
  return {
    async fetch(request: Request, env: Env, ctx?: { waitUntil(promise: Promise<unknown>): void }): Promise<Response> {
      const url = new URL(request.url);
      const response = url.pathname === EVENT_PATH ? await collect(request, env, url, HOST, ctx)
        : url.pathname === ASK_PATH ? await ask(request, url, ctx)
        : url.pathname === MCP_PATH ? await serveMcp(request, url, env.ASSETS, paths, ctx)
        : url.pathname === SERVER_CARD_PATH ? await serveServerCard(request, url)
        : await answer(request, env, url, paths);
      const noindex = url.host !== HOST || isArchived(url.pathname);
      return noindex ? withHeaders(response, response.status, { 'X-Robots-Tag': 'noindex' }) : response;
    },
  };
}
