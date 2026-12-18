import { search } from '../constants/search.ts';

export const ASK_PATH = '/ask';
export const NLWEB_VERSION = '0.55';
const SEARCH_URL = `https://${search.appId}-dsn.algolia.net/1/indexes/${search.index}/query`;
const RESULT_LIMIT = 10;
export const MAX_QUERY_LENGTH = 512;
export const MAX_BODY_BYTES = 16384;
const CACHED_SECONDS = 300;
const LASTING = `public, max-age=${CACHED_SECONDS}`;
const UNSTORED = 'no-store';
const JSON_TYPE = 'application/json; charset=utf-8';
const PLAIN = 'text/plain; charset=utf-8';
const LEVELS = ['lvl0', 'lvl1', 'lvl2', 'lvl3', 'lvl4', 'lvl5', 'lvl6'];
const HEADERS = {
  'X-Robots-Tag': 'noindex',
  'Access-Control-Allow-Origin': '*',
  'Access-Control-Allow-Methods': 'GET, POST, OPTIONS',
  'Access-Control-Allow-Headers': 'Content-Type, Accept',
};

export type Hit = { url: string; hierarchy: Record<string, string | null>; description?: string; content?: string | null };
type Question = { text: string; streaming: boolean };
type FailureCode = 'INVALID_QUERY' | 'NO_RESULTS' | 'INTERNAL_ERROR';
type Item = Record<string, string>;
export type Wait = { waitUntil(promise: Promise<unknown>): void };
type EdgeCache = { match(key: Request): Promise<Response | undefined>; put(key: Request, response: Response): Promise<void> };

const answerMeta = { response_type: 'answer', response_format: 'conversational_search', version: NLWEB_VERSION };
const failureBody = (code: FailureCode, message: string) => ({ _meta: { response_type: 'failure', version: NLWEB_VERSION }, error: { code, message } });
export const edgeCache = () => (caches as unknown as { default: EdgeCache }).default;

function respond(status: number, body: string | null, headers: Record<string, string>) {
  return new Response(body, { status, headers: { 'Cache-Control': UNSTORED, ...HEADERS, ...headers } });
}

const json = (status: number, body: unknown, cacheControl = UNSTORED) =>
  respond(status, JSON.stringify(body), { 'Content-Type': JSON_TYPE, 'Cache-Control': cacheControl });
const invalid = (status: number, message: string) => json(status, failureBody('INVALID_QUERY', message));

function eventStream(results: Item[], cacheControl: string, failure?: ReturnType<typeof failureBody>) {
  const event = (name: string, data: unknown) => `event: ${name}\ndata: ${JSON.stringify(data)}\n\n`;
  const meta = failure ? failure._meta : answerMeta;
  const body = [
    event('start', { _meta: { ...meta, streaming: true } }),
    ...results.map((item, index) => event('result', { index, item })),
    ...(failure ? [event('error', failure)] : []),
    event('complete', { _meta: meta }),
  ].join('');
  return respond(200, body, { 'Content-Type': 'text/event-stream; charset=utf-8', 'Cache-Control': cacheControl });
}

export async function bodyWithin(request: Request, limit: number): Promise<string | null> {
  if (Number(request.headers.get('Content-Length')) > limit) return null;
  if (!request.body) return '';
  const reader = request.body.getReader();
  const chunks: Uint8Array[] = [];
  let size = 0;
  while (true) {
    const { done, value } = await reader.read();
    if (done) return new Blob(chunks).text();
    size += value.byteLength;
    if (size > limit) {
      await reader.cancel();
      return null;
    }
    chunks.push(value);
  }
}

async function questionIn(request: Request, url: URL): Promise<Question | Response> {
  const acceptsEvents = /(^|,)\s*text\/event-stream/i.test(request.headers.get('Accept') ?? '');
  if (request.method === 'GET') {
    const text = url.searchParams.get('query') ?? url.searchParams.get('q') ?? '';
    const streaming = url.searchParams.get('streaming');
    return { text, streaming: streaming === null ? acceptsEvents : streaming === 'true' };
  }
  const raw = await bodyWithin(request, MAX_BODY_BYTES);
  if (raw === null) return invalid(413, `The request body is longer than ${MAX_BODY_BYTES} bytes.`);
  let body: { query?: unknown; prefer?: { streaming?: unknown } };
  try {
    body = JSON.parse(raw);
  } catch {
    return invalid(400, 'The request body is not JSON. Send {"query": {"text": "<question>"}}.');
  }
  const query = body?.query;
  const text = typeof query === 'string' ? query : (query as { text?: unknown } | undefined)?.text;
  if (typeof text !== 'string') return invalid(400, 'The request body has no query.text string. Send {"query": {"text": "<question>"}}.');
  const preferred = body.prefer?.streaming;
  return { text, streaming: typeof preferred === 'boolean' ? preferred : acceptsEvents };
}

const ENTITIES: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ' };

const validCodePoint = (code: number) =>
  Number.isInteger(code) && code > 0 && code <= 0x10ffff && (code < 0xd800 || code > 0xdfff);

const decodeEntities = (text: string) =>
  text.replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (entity, name: string) => {
    if (name.startsWith('#')) {
      const code = name[1].toLowerCase() === 'x' ? parseInt(name.slice(2), 16) : Number(name.slice(1));
      return validCodePoint(code) ? String.fromCodePoint(code) : entity;
    }
    const key = name.toLowerCase();
    return Object.hasOwn(ENTITIES, key) ? ENTITIES[key] : entity;
  });

export const hitTitle = (hit: Hit) =>
  LEVELS.map(level => hit.hierarchy[level]).filter((value): value is string => Boolean(value)).map(decodeEntities).join(' > ');

function itemFrom(hit: Hit): Item {
  return {
    '@type': 'TechArticle',
    name: hitTitle(hit),
    url: hit.url,
    ...(hit.description && { description: decodeEntities(hit.description) }),
    ...(hit.content && { text: decodeEntities(hit.content) }),
  };
}

// The worker's searches, for /ask and the MCP server's search_docs (mcp.ts). Both use the worker's key and stay
// out of the index's analytics; English stop words are optional, and `removeWords` says which others are.
export async function searchIndex(query: string, hitsPerPage: number, removeWords: 'none' | 'lastWords', attributes: string[]): Promise<Hit[]> {
  const response = await fetch(SEARCH_URL, {
    method: 'POST',
    headers: { 'X-Algolia-Application-Id': search.appId, 'X-Algolia-API-Key': search.workerKey },
    body: JSON.stringify({
      query,
      hitsPerPage,
      removeWordsIfNoResults: removeWords,
      removeStopWords: ['en'],
      queryLanguages: ['en'],
      analytics: false,
      attributesToRetrieve: attributes,
      attributesToHighlight: [],
      attributesToSnippet: [],
    }),
  });
  if (!response.ok) throw new Error(`Search answered ${response.status}.`);
  return ((await response.json()) as { hits: Hit[] }).hits;
}

const searchDocs = async (text: string) => (await searchIndex(text, RESULT_LIMIT, 'none', ['hierarchy', 'url', 'description', 'content'])).map(itemFrom);

export const normalized = (query: string) => query.replace(/\s+/g, ' ').trim().toLowerCase();

async function answer({ text, streaming }: Question): Promise<Response> {
  let results: Item[];
  try {
    results = await searchDocs(text);
  } catch {
    const failure = failureBody('INTERNAL_ERROR', 'The documentation search is unavailable. Try again later.');
    return streaming ? eventStream([], UNSTORED, failure) : json(500, failure);
  }
  const failure = results.length ? undefined : failureBody('NO_RESULTS', 'No documentation matches the query.');
  if (streaming) return eventStream(results, LASTING, failure);
  return json(200, failure ?? { _meta: answerMeta, results }, LASTING);
}

async function cachedAnswer(question: Question, url: URL, wait?: Wait): Promise<Response> {
  const key = new Request(`${url.origin}${ASK_PATH}?${new URLSearchParams({ query: question.text, streaming: String(question.streaming) })}`);
  const cache = edgeCache();
  const cached = await cache.match(key);
  if (cached) return cached;
  const response = await answer(question);
  if (response.headers.get('Cache-Control') !== LASTING) return response;
  const stored = cache.put(key, response.clone());
  if (wait) wait.waitUntil(stored);
  else await stored;
  return response;
}

export async function ask(request: Request, url: URL, wait?: Wait): Promise<Response> {
  if (request.method === 'OPTIONS') return respond(204, null, { 'Content-Type': PLAIN });
  if (request.method !== 'GET' && request.method !== 'POST') {
    return respond(405, 'Use POST /ask with a JSON body, or GET /ask?query=<question>.\n', { 'Content-Type': PLAIN, Allow: 'GET, POST, OPTIONS' });
  }
  const asked = await questionIn(request, url);
  if (asked instanceof Response) return asked;
  const question = { ...asked, text: normalized(asked.text) };
  if (!question.text) return invalid(400, 'The query is empty.');
  if (question.text.length > MAX_QUERY_LENGTH) return invalid(400, `The query is longer than ${MAX_QUERY_LENGTH} characters.`);
  return request.method === 'GET' ? cachedAnswer(question, url, wait) : answer(question);
}
