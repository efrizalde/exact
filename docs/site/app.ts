import type { Answer, Result, Sources } from './app.contract.d.ts';
import { overview, pages } from './content/index.ts';
import nav from './content/nav.ts';
import { search } from './constants/search.ts';
import { archivedVersions, LATEST_VERSION, resolveArchivedIndexAlias, resolveLatestAlias, versionPrefix } from './constants/versions.ts';
import type { markdownHeadings } from './tools/markdown-headings.ts';

export const appId = 'dev.exact.docs';
const SEARCH_HOST = 'https://SNB9MIQMWS-dsn.algolia.net';
export const grants = `net.fetch ${SEARCH_HOST}`;

type Page = Result<'loadPage'>;
type Marked = { value?: string };
type DocSearchHit = {
  objectID: string;
  url: string;
  hierarchy: Record<string, string | null>;
  description?: string;
  _highlightResult?: { hierarchy?: Record<string, Marked>; description?: Marked };
  _snippetResult?: { content?: Marked };
};
type SearchSection = Result<'searchDocs'>[number];
type SearchHit = SearchSection['hits'][number];

const MARK_START = '\u0001';
const MARK_END = '\u0002';
const LEVELS = ['lvl0', 'lvl1', 'lvl2', 'lvl3', 'lvl4', 'lvl5', 'lvl6'];
const SECTION_LEVELS = LEVELS.slice(2);
const SECTIONS_PER_PAGE = 5;
const ENTITIES: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'" };

const decoded = (text: string) =>
  text.replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (entity, name: string) =>
    name.startsWith('#x') || name.startsWith('#X')
      ? String.fromCodePoint(parseInt(name.slice(2), 16))
      : name.startsWith('#')
        ? String.fromCodePoint(Number(name.slice(1)))
        : (ENTITIES[name.toLowerCase()] ?? entity),
  );

const markedParts = (id: string, marked: string) =>
  marked
    .split(MARK_START)
    .flatMap((chunk, i) => {
      const [inside, after] = i === 0 ? ['', chunk] : chunk.split(MARK_END);
      return [{ text: decoded(inside ?? ''), mark: true }, { text: decoded(after ?? ''), mark: false }];
    })
    .filter(part => part.text !== '')
    .map((part, i) => ({ id: `${id}-${i}`, ...part }));

const highlighted = (hit: DocSearchHit, level: string) => hit._highlightResult?.hierarchy?.[level]?.value ?? hit.hierarchy[level] ?? '';

const pageRow = (path: string, hits: DocSearchHit[]): SearchHit => {
  const [first] = hits;
  const descriptions = hits.map(hit => hit._highlightResult?.description?.value ?? hit.description ?? '');
  const snippets = hits.map(hit => hit._snippetResult?.content?.value ?? '');
  const texts = [...descriptions, ...snippets].filter(text => text !== '');
  return {
    id: `${first.objectID}-page`,
    href: path,
    title: markedParts(`${first.objectID}-t`, highlighted(first, 'lvl1') || highlighted(first, 'lvl0')),
    description: markedParts(`${first.objectID}-d`, texts.find(text => text.includes(MARK_START)) ?? texts[0] ?? ''),
    nested: false,
    index: 0,
  };
};

const sectionRows = (path: string, hits: DocSearchHit[]): SearchHit[] =>
  [...new Map(hits.map(hit => [new URL(hit.url).hash, hit] as const).filter(([hash]) => hash !== '')).entries()]
    .slice(0, SECTIONS_PER_PAGE)
    .map(([hash, hit]) => ({
      id: hit.objectID,
      href: `${path}${hash}`,
      title: markedParts(`${hit.objectID}-t`, highlighted(hit, SECTION_LEVELS.findLast(level => hit.hierarchy[level]) ?? 'lvl1')),
      description: [],
      nested: true,
      index: 0,
    }));

const numbered = (sections: SearchSection[]): SearchSection[] => {
  let next = 0;
  return sections.map(section => ({ ...section, hits: section.hits.map(hit => ({ ...hit, index: next++ })) }));
};

const groupedBy = <T>(items: T[], key: (item: T) => string) =>
  items.reduce((groups, item) => groups.set(key(item), [...(groups.get(key(item)) ?? []), item]), new Map<string, T[]>());

const tabOf = (section: string) => nav.tabs.find(tab => tab.id === nav.groups.find(group => group.title === section)?.tab)?.title ?? '';

const heading = (section: string) => {
  const tab = tabOf(section);
  return tab !== '' && tab !== section ? `${tab} › ${section}` : section;
};

const sectioned = (hits: DocSearchHit[], current: string): SearchSection[] => {
  const pages = groupedBy(hits, hit => new URL(hit.url).pathname);
  const sections = groupedBy([...pages.keys()], path => pages.get(path)![0].hierarchy.lvl0 || 'Documentation');
  const order = (section: string) => (section === current ? '' : heading(section));
  return numbered(
    [...sections.entries()].sort(([a], [b]) => order(a).localeCompare(order(b))).map(([section, paths]) => ({
      id: section,
      title: heading(section),
      hits: paths.flatMap(path => [pageRow(path, pages.get(path)!), ...sectionRows(path, pages.get(path)!)]),
    })),
  );
};

const suggested: SearchSection[] = numbered(
  nav.suggestions.map(group => ({
    id: group.title,
    title: heading(group.title),
    hits: group.items.map(item => ({
      id: `suggested-${item.route}`,
      href: item.href,
      title: [{ id: `suggested-${item.route}-t`, text: item.title, mark: false }],
      description: [{ id: `suggested-${item.route}-d`, text: item.description, mark: false }],
      nested: false,
      index: 0,
    })),
  })),
);

const none = { title: '', href: '' };
const missing: Page = {
  slug: 'notfound',
  version: LATEST_VERSION,
  path: '',
  canonical: '',
  movedFrom: [],
  section: '',
  crumbs: [],
  title: 'Page Not Found',
  headTitle: 'Page Not Found',
  description: 'No page of the Exact docs is at this address.',
  updated: '',
  prev: none,
  next: none,
  editUrl: '',
  feedbackUrl: '',
  markdownPath: '',
  claudeUrl: '',
  claudeCodeUrl: '',
  chatgptUrl: '',
  codexUrl: '',
  cursorUrl: '',
  t3Url: '',
  grokUrl: '',
  metaUrl: '',
  blocks: [],
  toc: [],
};

const words = (s: string) => s.toLowerCase().split(/[^a-z0-9]+/).filter(w => w.length > 2);

const movedPages = async () => (await import('./content/redirects.ts')).default;

const cleaned = (url: string) => {
  const path = url.split(/[?#]/)[0].replace(/^\/+/, '/').replace(/\/index\.html$/, '/').replace(/\.(html|md)$/, '');
  return path.length > 1 ? path.replace(/\/+$/, '') : path;
};

// The not-found page's URL, as expo/docs' getRedirectPath reads it: no query or fragment, no index.html, .html
// or .md, no trailing slash. A listed old path gives its page; a page's own path (reached with a trailing slash
// or an extension) gives itself. Else the pages sharing the most words with the URL are suggested, as
// expo/docs' worker/url-recovery.ts suggests them.
async function resolve(url: string): Promise<Result<'resolveMoved'>> {
  if (!url) return { to: '', go: '', suggestions: [] };
  const moved = await movedPages();
  const clean = cleaned(url);
  const go = (to: string) => ({ to, go: `${to}?from=${encodeURIComponent(clean)}`, suggestions: [] });
  if (moved.redirects[clean]) return go(moved.redirects[clean]);
  const alias = resolveLatestAlias(clean) ?? resolveArchivedIndexAlias(clean);
  if (alias) {
    const location = `${alias}${url.slice(url.search(/[?#]|$/))}`;
    return { to: location, go: location, suggestions: [] };
  }
  if (clean !== url && moved.pages.some(p => p.path === clean)) return { to: clean, go: clean, suggestions: [] };
  const asked = new Set(words(clean));
  const suggestions = moved.pages
    .map(p => ({ p, score: words(`${p.path} ${p.title}`).filter(w => asked.has(w)).length }))
    .filter(x => x.score > 0)
    .sort((a, b) => b.score - a.score)
    .slice(0, 3)
    .map(({ p }) => ({ title: p.title, href: p.path }));
  return { to: '', go: '', suggestions };
}

const searchHits = async (body: Record<string, unknown>, exactHeld = false) => {
  const response = await fetch(`${SEARCH_HOST}/1/indexes/${search.index}/query`, {
    method: 'POST',
    headers: { 'X-Algolia-Application-Id': search.appId, 'X-Algolia-API-Key': search.searchKey },
    body: JSON.stringify(body),
    exactHeld,
  });
  if (!response.ok) throw new Error(`Search answered ${response.status}.`);
  return ((await response.json()) as { hits: DocSearchHit[] }).hits;
};

async function textAt(url: string, cache?: RequestCache) {
  const response = await fetch(url, { cache, exactHeld: true });
  if (!response.ok) throw new Error(`${url} answered ${response.status}.`);
  return await response.text();
}

async function pageAt(given: string) {
  const moved = await movedPages();
  const here = new URL(import.meta.url);
  const url = (given.startsWith('/') || /^https?:\/\//i.test(given)) && URL.canParse(given, here) ? new URL(given, here) : null;
  if (!url || ![here.origin, moved.origin].includes(url.origin)) throw new Error('path must start with "/", or be a URL of these docs.');
  const clean = cleaned(url.pathname);
  const aliased = resolveLatestAlias(clean) ?? resolveArchivedIndexAlias(clean) ?? clean;
  const path = moved.redirects[aliased] ?? (aliased === '/index' ? '/' : aliased);
  const page = moved.pages.find(page => page.path === path);
  if (!page) throw new Error(`No page is at ${clean}. search_docs and list_sections return the paths of the pages.`);
  return { ...page, location: `${path}${url.search}${url.hash}` };
}

const markdownAt = (route: string, cache?: RequestCache) => textAt(`/assets/markdown/${route}.md`, cache);

type PageInfo = {
  path: string;
  title: string;
  description: string;
  modificationDate: string;
  headings: ReturnType<typeof markdownHeadings>;
  digest: string;
};

async function pageInfoAt(route: string, cache?: RequestCache): Promise<PageInfo> {
  return JSON.parse(await textAt(`/assets/markdown/tools/${route}.json`, cache)) as PageInfo;
}

const plain = (heading: string) => heading.replaceAll('`', '').replace(/\s+/g, ' ').trim().toLowerCase();

function sectionsOf(markdown: string, headings: PageInfo['headings'], section: string, path: string) {
  const found = headings.flatMap((heading, index) => {
    if (plain(heading.text) !== plain(section)) return [];
    const parents: string[] = [];
    let level = heading.level;
    for (const earlier of headings.slice(0, index).reverse()) {
      if (earlier.level < level) {
        parents.unshift(markdown.slice(earlier.start, earlier.headingEnd).trimEnd());
        level = earlier.level;
      }
    }
    return [[...parents, markdown.slice(heading.start, heading.end)].join('\n').trimEnd()];
  });
  if (!found.length) throw new Error(`No heading on ${path} is "${section}". get_page_info returns the headings of a page.`);
  return found.join('\n\n');
}

function sectionsIn(area: string, section: string) {
  const inArea = (id: string) => nav.groups.filter(group => group.tab === id);
  if (!area) return nav.tabs.map(tab => ({ area: tab.id, sections: inArea(tab.id).map(group => group.title) }));
  if (!nav.tabs.some(tab => tab.id === area)) throw new Error(`No area is "${area}". The areas: ${nav.tabs.map(tab => tab.id).join(', ')}.`);
  const groups = inArea(area).filter(group => !section || group.title === section);
  if (!groups.length) throw new Error(`No section of ${area} is "${section}". Its sections: ${inArea(area).map(group => group.title).join(', ')}.`);
  return groups.flatMap(group =>
    group.items.map(item => {
      const parent = group.items.find(other => other.route === item.parent);
      return { section: group.title, ...(parent && { group: parent.title }), title: item.title, path: item.href };
    }),
  );
}

async function searchResults(query: string, limit: number) {
  if (!query.trim()) throw new Error('query must not be empty.');
  if (!Number.isInteger(limit) || limit < 1 || limit > 20) throw new Error('limit must be a whole number from 1 to 20.');
  // The index makes every word optional when nothing matches them all, so a question with one
  // unknown word would return unrelated pages. An agent's question drops its stop words and then
  // its trailing words only, so a query that matches nothing returns no hits.
  const hits = await searchHits({
    query: query.trim(),
    hitsPerPage: limit,
    removeWordsIfNoResults: 'lastWords',
    removeStopWords: ['en'],
    queryLanguages: ['en'],
    analyticsTags: ['search_docs'],
  }, true);
  return hits.map(hit => {
    const url = new URL(hit.url);
    return { title: LEVELS.map(level => hit.hierarchy[level]).filter(Boolean).join(' > '), path: `${url.pathname}${url.hash}` };
  });
}

const archivedBannerMarkdown = (path: string, origin: string) => {
  const archived = archivedVersions.find(v => {
    const prefix = versionPrefix(v.id);
    return path === prefix || path.startsWith(`${prefix}/`);
  });
  if (!archived) return '';
  const prefix = versionPrefix(archived.id);
  return `> ## Archived documentation\n> You are reading archived ${archived.label} documentation. For the latest documentation, fetch: ${origin}/llms.txt\n> Fetch the archived ${archived.label} index at: ${origin}${prefix}/llms.txt\n\n`;
};

const tools: Record<string, (path: string, text: string, count: number) => Promise<string>> = {
  search_docs: async (_path, query, limit) => JSON.stringify(await searchResults(query, limit)),
  get_page_markdown: async (given, section) => {
    const { path, route } = await pageAt(given);
    const { origin } = await movedPages();
    const banner = archivedBannerMarkdown(path, origin || new URL(import.meta.url).origin);
    if (!section) return banner + (await markdownAt(route));
    for (const cache of ['default', 'reload'] as const) {
      const { headings, digest } = await pageInfoAt(route, cache);
      const markdown = await markdownAt(route, cache);
      const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(markdown));
      const hex = Array.from(new Uint8Array(hash), byte => byte.toString(16).padStart(2, '0')).join('');
      if (hex === digest) return banner + sectionsOf(markdown, headings, section, path);
    }
    throw new Error(`The Markdown for ${path} changed while it was being read. Try again.`);
  },
  get_page_info: async given => {
    const { route } = await pageAt(given);
    const { path, title, description, modificationDate, headings } = await pageInfoAt(route);
    return JSON.stringify({ path, title, description, modificationDate, headings: headings.map(({ level, text }) => ({ level, text })) });
  },
  // Serve the overview from the same build as `moved.pages` rather than fetching unversioned `llms.txt` (#1388).
  get_site_overview: async () => (await overview()).default,
  list_sections: async (area, section) => JSON.stringify(sectionsIn(area, section)),
};

const sources: Sources = {
  // Only a route with no page is missing. A page whose module fails to download rejects, so the
  // reader is told and can try again.
  loadPage: async ([route]): Promise<Page> => {
    const load = pages[route];
    return load ? ((await load()).default as Page) : missing;
  },
  loadNav: async (): Promise<Result<'loadNav'>> => nav,
  resolveMoved: async ([url]): Promise<Result<'resolveMoved'>> => resolve(url),
  resolveToolPage: async ([given]): Promise<Result<'resolveToolPage'>> => {
    try {
      return { url: (await pageAt(given)).location, error: '' };
    } catch (error) {
      return { url: '', error: error instanceof Error ? error.message : String(error) };
    }
  },
  searchDocs: async ([query, section, mainSection]): Promise<Result<'searchDocs'>> => {
    if (query.trim() === '') return suggested;
    if (query.trim().length < 2) return [];
    const context = Object.entries({ section, mainSection })
      .filter(([, value]) => value !== '')
      .map(([attribute, value]) => `${attribute}:"${value.replaceAll('"', '\\"')}"`);
    const hits = await searchHits({
      query,
      hitsPerPage: 20,
      ...(context.length > 0 && { optionalFilters: context, sumOrFiltersScores: true }),
      attributesToRetrieve: ['hierarchy', 'url', 'description'],
      attributesToHighlight: ['hierarchy', 'description'],
      attributesToSnippet: ['content:24'],
      highlightPreTag: MARK_START,
      highlightPostTag: MARK_END,
    });
    return sectioned(hits, section);
  },
  answerTool: async ([tool, path, text, count]): Promise<Result<'answerTool'>> => {
    const read = tools[tool];
    if (!read) return { failed: false, text: '' };
    try {
      return { failed: false, text: await read(path, text, count) };
    } catch (error) {
      return { failed: true, text: error instanceof Error ? error.message : String(error) };
    }
  },
  fetchMarkdown: async ([route]): Promise<Result<'fetchMarkdown'>> => {
    const response = await fetch(`/assets/markdown/${route}.md`);
    if (!response.ok) throw new Error(`The page's Markdown answered ${response.status}.`);
    return { text: await response.text() };
  },
  pageAddress: async ([path]): Promise<Result<'pageAddress'>> => ({ url: new URL(path, import.meta.url).href }),
};

export const answer: Answer = (source, args, store, storage, native) => sources[source](args, store, storage, native);
