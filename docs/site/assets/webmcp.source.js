(() => {
  const mc = document.modelContext;
  if (!mc || typeof mc.registerTool !== 'function') return;

  const SEARCH_HOST = 'https://SNB9MIQMWS-dsn.algolia.net';
  const SEARCH_APP_ID = 'SNB9MIQMWS';
  const SEARCH_KEY = '52773430b6f61a807e7704bda6f3829b';
  const SEARCH_INDEX = 'exact_docs';
  const LEVELS = ['lvl0', 'lvl1', 'lvl2', 'lvl3', 'lvl4', 'lvl5', 'lvl6'];
  const ARCHIVED_VERSIONS = [{ id: 'exact2', label: 'Exact 2', prefix: '/docs/exact2' }];

  let siteDataPromise = null;
  const loadSiteData = () => (siteDataPromise ??= fetch('/assets/content/site-data.json').then(r => {
    if (!r.ok) throw new Error(`site-data answered ${r.status}.`);
    return r.json();
  }));

  const cleaned = url => {
    const path = url.split(/[?#]/)[0].replace(/^\/+/, '/').replace(/\/index\.html$/, '/').replace(/\.(html|md)$/, '');
    return path.length > 1 ? path.replace(/\/+$/, '') : path;
  };

  const resolveLatestAlias = path => {
    if (path === '/docs/latest') return '/docs';
    if (path.startsWith('/docs/latest/')) return `/docs/${path.slice('/docs/latest/'.length)}`;
    return null;
  };

  const resolveArchivedIndexAlias = path => {
    for (const v of ARCHIVED_VERSIONS) {
      if (path === v.prefix) return `${v.prefix}/start`;
    }
    return null;
  };

  async function textAt(url, cache) {
    const response = await fetch(url, cache ? { cache } : undefined);
    if (!response.ok) throw new Error(`${url} answered ${response.status}.`);
    return await response.text();
  }

  async function pageAt(given) {
    const data = await loadSiteData();
    const raw = given || location.pathname;
    const here = new URL(location.href);
    const url = (raw.startsWith('/') || /^https?:\/\//i.test(raw)) && URL.canParse(raw, here) ? new URL(raw, here) : null;
    if (!url || ![here.origin, data.origin].includes(url.origin)) throw new Error('path must start with "/", or be a URL of these docs.');
    const clean = cleaned(url.pathname);
    const aliased = resolveLatestAlias(clean) ?? resolveArchivedIndexAlias(clean) ?? clean;
    const path = data.redirects[aliased] ?? (aliased === '/index' ? '/' : aliased);
    const page = data.pages.find(p => p.path === path);
    if (!page) throw new Error(`No page is at ${clean}. search_docs and list_sections return the paths of the pages.`);
    return { ...page, location: `${path}${url.search}${url.hash}` };
  }

  const plain = heading => heading.replaceAll('`', '').replace(/\s+/g, ' ').trim().toLowerCase();

  function sectionsOf(markdown, headings, section, path) {
    const found = headings.flatMap((heading, index) => {
      if (plain(heading.text) !== plain(section)) return [];
      const parents = [];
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

  function archivedBannerMarkdown(path, origin) {
    const archived = ARCHIVED_VERSIONS.find(v => path === v.prefix || path.startsWith(`${v.prefix}/`));
    if (!archived) return '';
    return `> ## Archived documentation\n> You are reading archived ${archived.label} documentation. For the latest documentation, fetch: ${origin}/llms.txt\n> Fetch the archived ${archived.label} index at: ${origin}${archived.prefix}/llms.txt\n\n`;
  }

  async function searchDocs(query, limit) {
    if (typeof query !== 'string' || !query.trim()) throw new Error('query must not be empty.');
    const count = limit === undefined ? 10 : Number(limit);
    if (!Number.isInteger(count) || count < 1 || count > 20) throw new Error('limit must be a whole number from 1 to 20.');
    const response = await fetch(`${SEARCH_HOST}/1/indexes/${SEARCH_INDEX}/query`, {
      method: 'POST',
      headers: { 'X-Algolia-Application-Id': SEARCH_APP_ID, 'X-Algolia-API-Key': SEARCH_KEY },
      body: JSON.stringify({
        query: query.trim(),
        hitsPerPage: count,
        removeWordsIfNoResults: 'lastWords',
        removeStopWords: ['en'],
        queryLanguages: ['en'],
        analyticsTags: ['search_docs'],
      }),
    });
    if (!response.ok) throw new Error(`Search answered ${response.status}.`);
    const { hits } = await response.json();
    return JSON.stringify(hits.map(hit => {
      const url = new URL(hit.url);
      return { title: LEVELS.map(level => hit.hierarchy[level]).filter(Boolean).join(' > '), path: `${url.pathname}${url.hash}` };
    }));
  }

  async function getPageMarkdown(path, section) {
    const page = await pageAt(path || '');
    const data = await loadSiteData();
    const banner = archivedBannerMarkdown(page.path, data.origin || location.origin);
    if (!section) return banner + (await textAt(`/assets/markdown/${page.route}.md`));
    for (const cache of ['default', 'reload']) {
      const info = JSON.parse(await textAt(`/assets/markdown/tools/${page.route}.json`, cache));
      const markdown = await textAt(`/assets/markdown/${page.route}.md`, cache);
      const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(markdown));
      const hex = Array.from(new Uint8Array(hash), byte => byte.toString(16).padStart(2, '0')).join('');
      if (hex === info.digest) return banner + sectionsOf(markdown, info.headings, section, page.path);
    }
    throw new Error(`The Markdown for ${page.path} changed while it was being read. Try again.`);
  }

  async function getPageInfo(path) {
    const page = await pageAt(path || '');
    const info = JSON.parse(await textAt(`/assets/markdown/tools/${page.route}.json`));
    return JSON.stringify({
      path: info.path,
      title: info.title,
      description: info.description,
      modificationDate: info.modificationDate,
      headings: info.headings.map(({ level, text }) => ({ level, text })),
    });
  }

  async function getSiteOverview() {
    return await textAt('/llms.txt');
  }

  async function listSections(area, section) {
    const data = await loadSiteData();
    const inArea = id => data.groups.filter(group => group.tab === id);
    if (!area) return JSON.stringify(data.tabs.map(tab => ({ area: tab.id, sections: inArea(tab.id).map(group => group.title) })));
    if (!data.tabs.some(tab => tab.id === area)) throw new Error(`No area is "${area}". The areas: ${data.tabs.map(tab => tab.id).join(', ')}.`);
    const groups = inArea(area).filter(group => !section || group.title === section);
    if (!groups.length) throw new Error(`No section of ${area} is "${section}". Its sections: ${inArea(area).map(group => group.title).join(', ')}.`);
    return JSON.stringify(groups.flatMap(group =>
      group.items.map(item => {
        const parent = group.items.find(other => other.route === item.parent);
        return { section: group.title, ...(parent && { group: parent.title }), title: item.title, path: item.href };
      }),
    ));
  }

  async function navigatePage(path) {
    const search = document.getElementById('search');
    if (search?.open) throw new Error('Close the search dialog before opening a page.');
    const target = await pageAt(path || '');
    if (target.location !== `${location.pathname}${location.search}${location.hash}`) {
      location.assign(target.location);
    }
    return `Opened ${target.path}.`;
  }

  const run = async fn => {
    try {
      const value = await fn();
      return { outcome: 'ok', value };
    } catch (error) {
      return { outcome: 'failed', message: error instanceof Error ? error.message : String(error) };
    }
  };

  const baseController = new AbortController();
  let navController = new AbortController();

  const initial = [
    mc.registerTool({
      name: 'search_docs',
      title: 'Search Exact docs',
      description: 'Searches the Exact docs and returns the matching sections as JSON, each with a title and a path. Pass a path to get_page_markdown to read a result.',
      inputSchema: {
        type: 'object',
        properties: {
          query: { type: 'string', title: 'Query', description: 'What to search for.' },
          limit: { type: 'integer', title: 'Limit', description: 'How many results to return, from 1 to 20.' },
        },
        required: ['query', 'limit'],
      },
      outputSchema: {
        type: 'object',
        properties: { outcome: { type: 'string' }, value: { type: 'string' }, message: { type: 'string' } },
      },
      annotations: { readOnlyHint: true, destructiveHint: false, idempotentHint: true, openWorldHint: false },
      execute: input => run(() => searchDocs(input?.query, input?.limit)),
    }, { signal: baseController.signal }),
    mc.registerTool({
      name: 'get_page_markdown',
      title: 'Get Exact docs page as Markdown',
      description: 'Returns a page of the Exact docs as Markdown. With a section, it returns only the parts under the headings that match, each with its parent headings.',
      inputSchema: {
        type: 'object',
        properties: {
          path: { type: 'string', title: 'Path', description: 'A path that starts with "/", such as /docs/start, or a URL of these docs. Empty for the current page.' },
          section: { type: 'string', title: 'Section', description: 'A heading that get_page_info returns. The match ignores case and backticks. Empty for the whole page.' },
        },
        required: ['path', 'section'],
      },
      outputSchema: {
        type: 'object',
        properties: { outcome: { type: 'string' }, value: { type: 'string' }, message: { type: 'string' } },
      },
      annotations: { readOnlyHint: true, destructiveHint: false, idempotentHint: true, openWorldHint: false },
      execute: input => run(() => getPageMarkdown(input?.path, input?.section)),
    }, { signal: baseController.signal }),
    mc.registerTool({
      name: 'get_page_info',
      title: 'Get Exact docs page details',
      description: 'Returns the path, the title, the description, the date of the last change and the headings of a page of the Exact docs as JSON, without the page\'s text. Use it to find a section before reading the page with get_page_markdown.',
      inputSchema: {
        type: 'object',
        properties: {
          path: { type: 'string', title: 'Path', description: 'A path that starts with "/", such as /docs/start, or a URL of these docs. Empty for the current page.' },
        },
        required: ['path'],
      },
      outputSchema: {
        type: 'object',
        properties: { outcome: { type: 'string' }, value: { type: 'string' }, message: { type: 'string' } },
      },
      annotations: { readOnlyHint: true, destructiveHint: false, idempotentHint: true, openWorldHint: false },
      execute: input => run(() => getPageInfo(input?.path)),
    }, { signal: baseController.signal }),
    mc.registerTool({
      name: 'get_site_overview',
      title: 'Get Exact docs overview',
      description: 'Returns llms.txt: an index of every page of the Exact docs, each with its Markdown URL and a short description.',
      inputSchema: {
        type: 'object',
        properties: {},
      },
      outputSchema: {
        type: 'object',
        properties: { outcome: { type: 'string' }, value: { type: 'string' }, message: { type: 'string' } },
      },
      annotations: { readOnlyHint: true, destructiveHint: false, idempotentHint: true, openWorldHint: false },
      execute: () => run(() => getSiteOverview()),
    }, { signal: baseController.signal }),
    mc.registerTool({
      name: 'list_sections',
      title: 'List Exact docs sections',
      description: 'With an empty area, returns each area of the sidebar with the names of its sections as JSON. With an area, returns the pages of that area, or of one of its sections, each with a title and a path.',
      inputSchema: {
        type: 'object',
        properties: {
          area: { type: 'string', title: 'Area', description: 'A sidebar area: home, learn or reference. Empty for each area with the names of its sections.' },
          section: { type: 'string', title: 'Section', description: 'A section name that an empty area returns. Empty for each section of the area.' },
        },
        required: ['area', 'section'],
      },
      outputSchema: {
        type: 'object',
        properties: { outcome: { type: 'string' }, value: { type: 'string' }, message: { type: 'string' } },
      },
      annotations: { readOnlyHint: true, destructiveHint: false, idempotentHint: true, openWorldHint: false },
      execute: input => run(() => listSections(input?.area, input?.section)),
    }, { signal: baseController.signal }),
    registerNavigate(),
  ];

  function registerNavigate() {
    navController = new AbortController();
    return mc.registerTool({
      name: 'navigate_page',
      title: 'Open an Exact docs page',
      description: 'Opens a page of the Exact docs in this tab.',
      inputSchema: {
        type: 'object',
        properties: {
          path: { type: 'string', title: 'Path', description: 'A path that starts with "/", such as /docs/start, or a URL of these docs. It can end with a fragment. Empty for the current page.' },
        },
        required: ['path'],
      },
      outputSchema: {
        type: 'object',
        properties: { outcome: { type: 'string' }, value: { type: 'string' }, message: { type: 'string' } },
      },
      annotations: { readOnlyHint: false, destructiveHint: false, idempotentHint: false, openWorldHint: false },
      execute: input => run(() => navigatePage(input?.path)),
    }, { signal: navController.signal });
  }

  const settled = Promise.all(initial).then(() => {});
  if (typeof mc.waitForToolsUntil === 'function') mc.waitForToolsUntil(settled);
  const handoff = window.exact?.webmcpReady;
  if (window.exact && 'webmcpReady' in window.exact) delete window.exact.webmcpReady;
  if (typeof handoff === 'function') settled.then(handoff);

  const searchDialog = document.getElementById('search');
  if (searchDialog) {
    let wasOpen = Boolean(searchDialog.open);
    const syncAvailability = () => {
      const isOpen = Boolean(searchDialog.open);
      if (isOpen === wasOpen) return;
      wasOpen = isOpen;
      if (isOpen) {
        navController.abort();
      } else {
        const next = Promise.resolve(registerNavigate()).then(() => {});
        if (typeof mc.waitForToolsUntil === 'function') mc.waitForToolsUntil(next);
      }
    };
    new MutationObserver(syncAvailability).observe(searchDialog, { attributes: true, attributeFilter: ['open'] });
    searchDialog.addEventListener('close', syncAvailability);
  }
})();
