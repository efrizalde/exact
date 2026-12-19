import { createHash } from 'node:crypto';
import { copyFileSync, cpSync, existsSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { nonPageRules, redirects } from '../constants/redirects.ts';
import { ogSiteName, ogTitle, site } from '../constants/site.ts';
import { archivedVersions, LATEST_VERSION, type ArchivedVersion } from '../constants/versions.ts';
import { SERVER, SERVER_CARD_PATH } from '../worker/mcp.ts';
import { bySection, checkSitemapSectionTypes, SITEMAP_SECTION_TYPES, siteOverview, versionOverview } from './page-lists.ts';
import type { AnchorTarget } from './headings.ts';

const SITE = resolve(import.meta.dir, '..');
const DIST = resolve(SITE, process.argv[2] ?? 'dist');
const ORIGIN = site.origin;

type Page = {
  version?: string;
  path: string;
  movedHeadings?: [string, AnchorTarget][];
  route: string;
  title: string;
  headTitle: string;
  description: string;
  source: string;
  section: string;
  updated: string;
  breadcrumbs: { name: string; path: string }[];
};

const pages: Page[] = JSON.parse(readFileSync(join(SITE, 'content/pages.json'), 'utf8'));
const rawRoutesPath = join(DIST, 'routes.json');
if (existsSync(rawRoutesPath)) {
  const rawRoutes = JSON.parse(readFileSync(rawRoutesPath, 'utf8')) as Record<string, unknown>;
  if (!('files' in rawRoutes) && Object.values(rawRoutes).every(v => typeof v === 'string')) {
    for (const [url, file] of Object.entries(rawRoutes as Record<string, string>)) {
      const src = join(DIST, file);
      if (!existsSync(src)) continue;
      const target = url === '/' ? 'index.html' : url === '/404' ? '404.html' : `${url.slice(1)}/index.html`;
      const dest = join(DIST, target);
      mkdirSync(dirname(dest), { recursive: true });
      renameSync(src, dest);
    }
    rmSync(join(DIST, 'snapshots'), { recursive: true, force: true });
  }
}
if (!existsSync(join(DIST, 'index.html'))) throw new Error(`${DIST} has no index.html: run build-web first`);

for (const dir of ['assets/fonts', 'assets/favicons', 'assets/markdown', 'assets/content', 'assets/images', 'assets/landing']) {
  const src = join(SITE, dir);
  if (existsSync(src)) cpSync(src, join(DIST, dir), { recursive: true });
}
const analyticsSrc = join(SITE, 'assets/analytics.js');
if (existsSync(analyticsSrc)) copyFileSync(analyticsSrc, join(DIST, 'assets/analytics.js'));

const hashedFonts: Record<string, string> = {};
const tokensCss = readFileSync(join(SITE, 'tokens.css'), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '').trim();
let inlineSiteCss = readFileSync(join(SITE, 'assets/site.css'), 'utf8');
const fontsDistDir = join(DIST, 'assets/fonts');
if (existsSync(fontsDistDir)) {
  for (const name of readdirSync(fontsDistDir, { encoding: 'utf8' }).filter(f => f.endsWith('.woff2') && !/-[0-9a-f]{12}\.woff2$/.test(f))) {
    const bytes = readFileSync(join(fontsDistDir, name));
    const hash = createHash('sha256').update(bytes).digest('hex').slice(0, 12);
    const stem = name.slice(0, -'.woff2'.length);
    const hashed = `${stem}-${hash}.woff2`;
    writeFileSync(join(fontsDistDir, hashed), bytes);
    hashedFonts[`assets/fonts/${name}`] = `assets/fonts/${hashed}`;
    inlineSiteCss = inlineSiteCss.replaceAll(`/assets/fonts/${name}`, `/assets/fonts/${hashed}`);
  }
}
const FONT_PRELOADS = Object.values(hashedFonts)
  .map(path => `<link rel="preload" href="/${path}" as="font" type="font/woff2" crossorigin>`)
  .join('');
const INLINE_SITE_STYLE = `${FONT_PRELOADS}<style>:root { scrollbar-gutter: stable; }\n${tokensCss}\n${inlineSiteCss}</style>`;
const ogImageSrc = join(SITE, site.shareImage.replace(/^\/+/, ''));
if (existsSync(ogImageSrc)) {
  const ogDest = join(DIST, site.shareImage.replace(/^\/+/, ''));
  mkdirSync(dirname(ogDest), { recursive: true });
  copyFileSync(ogImageSrc, ogDest);
}

const webmcpSource = readFileSync(join(SITE, 'assets/webmcp.source.js'), 'utf8');
const webmcpHash = createHash('sha256').update(webmcpSource).digest('hex').slice(0, 12);
const webmcpFile = `webmcp-${webmcpHash}.js`;
writeFileSync(join(DIST, webmcpFile), webmcpSource);

const landingBuild = await Bun.build({
  entrypoints: [join(SITE, 'assets/landing-art/index.mjs')],
  target: 'browser', format: 'esm', minify: true,
});
if (!landingBuild.success || landingBuild.outputs.length !== 1) {
  throw new AggregateError(landingBuild.logs, 'Could not bundle the landing artwork');
}
const landingLicense = readFileSync(new URL('../LICENSE', import.meta.resolve('three')), 'utf8');
const landingScript = `/*!\n${landingLicense}*/\n${await landingBuild.outputs[0].text()}`;
const landingHash = createHash('sha256').update(landingScript).digest('hex').slice(0, 12);
const landingFile = `assets/landing-art.${landingHash}.js`;
writeFileSync(join(DIST, landingFile), landingScript);
const landingHead = `<style>${readFileSync(join(SITE, 'assets/landing.css'), 'utf8')}</style><script type="module" src="/${landingFile}"></script>`;

const archivedById = new Map<string, ArchivedVersion>(archivedVersions.map(v => [v.id, v]));
const versionOf = (p: Page) => p.version ?? LATEST_VERSION;
const isArchived = (p: Page) => versionOf(p) !== LATEST_VERSION;
const latestPages = pages.filter(p => !isArchived(p));

const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const withSlash = (p: string) => (p === '/' ? p : `${p}/`);
const htmlOf = (path: string) => (path === '/' ? 'index.html' : `${path.slice(1)}/index.html`);
const mdPath = (p: string) => `${p === '/' ? '/index' : p}.md`;
const mdUrl = (p: Page) => `${ORIGIN}${mdPath(p.path)}`;

const archivedRootRedirects = archivedVersions.flatMap(v => [
  `/docs/${v.id} /docs/${v.id}/start 301`,
  `/docs/${v.id}/ /docs/${v.id}/start 301`,
  `/docs/${v.id}.md /docs/${v.id}/start.md 301`,
]);

const rules = [
  '# Generated by tools/postbuild.ts from constants/redirects.ts. Do not edit.',
  ...Object.entries(redirects).flatMap(([from, to]) => [`${from} ${to} 301`, `${withSlash(from)} ${to} 301`, `${mdPath(from)} ${mdPath(to)} 301`]),
  '# A page reached with a trailing slash goes to its path: the router matches no route that ends in "/".',
  ...pages.filter(p => p.path !== '/').map(p => `${withSlash(p.path)} ${p.path} 301`),
  '# The paths that are not pages.',
  ...archivedRootRedirects,
  ...nonPageRules.map(({ from, to, status }) => `${from} ${to} ${status}`),
];
writeFileSync(join(DIST, '_redirects'), `${rules.join('\n')}\n`);

for (const [from, to] of Object.entries(redirects)) {
  const dir = join(DIST, from.slice(1));
  mkdirSync(dir, { recursive: true });
  const href = esc(ORIGIN + to);
  writeFileSync(
    join(dir, 'index.html'),
    `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Moved</title><link rel="canonical" href="${href}"><meta name="robots" content="noindex"><meta http-equiv="refresh" content="0; url=${esc(`${to}?from=${encodeURIComponent(from)}`)}"></head><body><a href="${esc(to)}">This page has moved.</a></body></html>\n`
  );
}

const frontmatter = (p: Page) => {
  const fields: [string, string | boolean][] = [
    ['title', p.title],
    ['description', p.description],
    ...(isArchived(p) ? [['version', versionOf(p)], ['archived', true]] as [string, string | boolean][] : []),
    ...(p.updated ? [['modificationDate', p.updated]] as [string, string | boolean][] : []),
  ];
  return `---\n${fields.map(([k, v]) => `${k}: ${JSON.stringify(v)}`).join('\n')}\n---\n\n`;
};

const agentInstructions = (p: Page) => !isArchived(p) ? `<AgentInstructions>

## Submitting feedback

Check \`exact feedback status\` before recording a note. If feedback is set to \`never\`, skip it.
Keep notes local unless the user agrees to send them. Omit personal information and secrets.
Include this page in the note with \`exact feedback note --kind rough --summary "Exact docs: ${ORIGIN + p.path}: <what was wrong or missing>"\`.

</AgentInstructions>
` : `<AgentInstructions>

## Submitting feedback

From the app's directory, read \`bun exact.mjs feedback status\`. Under \`never\`, keep no note.
Respect \`EXACT_FEEDBACK=0\` and do not change the policy.

Otherwise record specific, actionable feedback with:
\`bun exact.mjs feedback note "Exact docs: ${ORIGIN + p.path}: <what was wrong or missing>"\`

The note goes to Expo only as that status allows. Include no secrets or personal data.

</AgentInstructions>
`;

const markdownCallout = (p: Page) => {
  const archived = archivedById.get(versionOf(p));
  if (archived) {
    return `> ## Archived documentation\n> You are reading archived ${archived.label} documentation. For the latest documentation, fetch: ${ORIGIN}/llms.txt\n> Fetch the archived ${archived.label} index at: ${ORIGIN}/docs/${archived.id}/llms.txt\n\n`;
  }
  return `> ## Documentation index\n> Fetch the complete documentation index at: ${ORIGIN}/llms.txt\n> Use this file to discover all available pages before exploring further.\n\n`;
};

for (const p of pages) {
  const markdown = join(DIST, 'assets/markdown', `${p.route}.md`);
  if (!existsSync(markdown)) throw new Error(`${markdown} is missing: run tools/gen.ts before build`);
  const body = readFileSync(markdown, 'utf8').replace(/^(# .*\n)\n?/, (_, line: string) => `${line}\n${agentInstructions(p)}\n`);
  const out = join(DIST, p.path === '/' ? 'index.md' : `${p.path.slice(1)}.md`);
  mkdirSync(dirname(out), { recursive: true });
  writeFileSync(out, `${frontmatter(p)}${markdownCallout(p)}${body}`);
}

copyFileSync(join(SITE, 'assets/favicons/favicon.ico'), join(DIST, 'favicon.ico'));
const FAVICON = [
  '<link rel="icon" href="/assets/favicons/favicon.svg" type="image/svg+xml">',
  ...[48, 32, 16].map(s => `<link rel="icon" href="/assets/favicons/favicon-${s}x${s}.png" type="image/png" sizes="${s}x${s}">`),
  '<link rel="apple-touch-icon" href="/assets/favicons/apple-touch-icon.png">',
].join('');

const BASE = '<base href="/">';
const STATE_PREFIX = 'dev.exact.docs:';
const PREPAINT = `${BASE}<script>try{if(JSON.parse(localStorage.getItem(${JSON.stringify(STATE_PREFIX + 'sidebar')}))===false)document.documentElement.dataset.sidebar="hidden";const t=localStorage.getItem(${JSON.stringify(STATE_PREFIX + 'theme')});if(t==="light"||t==="dark")document.documentElement.dataset.theme=t;}catch{}if(document.modelContext&&typeof document.modelContext.waitForToolsUntil==="function"){let done;const p=new Promise(r=>{done=r;});window.exact=window.exact||{};window.exact.webmcpReady=done;document.modelContext.waitForToolsUntil(p);}</script>`;

const json = (value: unknown) => JSON.stringify(value).replace(/</g, '\\u003c');
const EXPO = {
  '@type': 'Organization',
  '@id': 'https://expo.dev/#organization',
  name: 'Expo',
  legalName: '650 Industries, Inc.',
  description: 'Expo is an open-source platform for making universal native apps for Android, iOS, and the web with JavaScript and React.',
  url: 'https://expo.dev',
  contactPoint: { '@type': 'ContactPoint', contactType: 'customer support', url: 'https://expo.dev/contact' },
  address: {
    '@type': 'PostalAddress',
    streetAddress: '624 University Ave, FL1',
    addressLocality: 'Palo Alto',
    addressRegion: 'CA',
    postalCode: '94301',
    addressCountry: 'US',
  },
  logo: { '@type': 'ImageObject', url: 'https://docs.expo.dev/static/images/expo-logo.svg' },
  sameAs: [
    'https://github.com/expo',
    'https://www.npmjs.com/org/expo',
    'https://x.com/expo',
    'https://bsky.app/profile/expo.dev',
    'https://www.linkedin.com/company/expo-dev/',
    'https://www.youtube.com/@expodevelopers',
  ],
};
const byExpo = { '@id': EXPO['@id'] };
const WEBSITE = {
  '@type': 'WebSite',
  '@id': `${ORIGIN}/#website`,
  name: site.name,
  description: site.description,
  keywords: site.keywords,
  inLanguage: 'en',
  publisher: byExpo,
  ...(ORIGIN ? { url: `${ORIGIN}/` } : {}),
};
const graph = (...nodes: object[]) => ({ '@context': 'https://schema.org', '@graph': [...nodes, WEBSITE, EXPO] });

function structuredData(p: Page): object {
  if (p.path === '/' || p.path === '/docs') return graph();
  const article = {
    '@type': 'TechArticle',
    headline: p.title,
    description: p.description,
    inLanguage: 'en',
    ...(p.updated ? { dateModified: `${p.updated}T00:00:00Z` } : {}),
    ...(p.section ? { articleSection: p.section } : {}),
    ...(ORIGIN ? { image: ORIGIN + site.shareImage } : {}),
    author: byExpo,
    publisher: byExpo,
    isPartOf: { '@id': WEBSITE['@id'] },
    ...(ORIGIN ? { url: ORIGIN + p.path } : {}),
  };
  if (!ORIGIN || !p.breadcrumbs.length) return graph(article);
  const breadcrumb = {
    '@type': 'BreadcrumbList',
    itemListElement: [...p.breadcrumbs, { name: p.title, path: p.path }].map(({ name, path }, i) => ({ '@type': 'ListItem', position: i + 1, name, item: ORIGIN + path })),
  };
  return graph(article, breadcrumb);
}

const pageTags = (p: Page) => ({
  markdown: mdUrl(p),
  jsonLd: json(structuredData(p)),
  siteName: ogSiteName(p.path),
  ...(isArchived(p) ? { robots: 'noindex, follow' } : {}),
});

const SITE_TAGS = `<link rel="llms-txt" href="/llms.txt"><meta property="og:locale" content="${site.locale}"><meta name="twitter:site" content="${site.twitterSite}">`;

function shareMetaFor(p: Page | undefined): string {
  const path = p?.path ?? '/';
  const siteName = ogSiteName(path);
  const shareTitle = p ? ogTitle(p.path, p.headTitle) : `Page Not Found - ${site.name}`;
  const description = p?.description ?? 'No page of the Exact docs is at this address.';
  const ogType = 'website';
  const imageUrl = ORIGIN ? ORIGIN + site.shareImage : '';
  const tags = [
    `<meta property="og:type" content="${ogType}">`,
    `<meta property="og:site_name" content="${esc(siteName)}">`,
    `<meta property="og:title" content="${esc(shareTitle)}">`,
    `<meta property="og:description" content="${esc(description)}">`,
    ...(ORIGIN && p ? [`<meta property="og:url" content="${esc(ORIGIN + p.path)}">`, `<link rel="canonical" href="${esc(ORIGIN + p.path)}">`] : []),
    ...(imageUrl ? [
      `<meta property="og:image" content="${esc(imageUrl)}">`,
      `<meta property="og:image:url" content="${esc(imageUrl)}">`,
      `<meta property="og:image:secure_url" content="${esc(imageUrl)}">`,
      `<meta name="twitter:image" content="${esc(imageUrl)}">`,
    ] : []),
    '<meta name="twitter:card" content="summary_large_image">',
    `<meta name="twitter:title" content="${esc(shareTitle)}">`,
    `<meta name="twitter:description" content="${esc(description)}">`,
  ];
  return tags.join('');
}

// Fragments never reach the server. Only pages with moved headings need the lookup.
function followBookmark(page: Page): string {
  if (!page.movedHeadings?.length) return '';
  return `<script>(()=>{
    const moved = new Map(${json(page.movedHeadings)});
    function follow() {
      let id;
      try { id = decodeURIComponent(location.hash.slice(1)); } catch { return; }
      const target = moved.get(id);
      if (target) location.replace(target.path + location.search + '#' + target.fragment);
    }
    addEventListener('hashchange', follow);
    follow();
  })();</script>`;
}

function headFor(p: Page | undefined): string {
  const share = shareMetaFor(p);
  const webmcpTag = `<script defer src="./${webmcpFile}"></script>`;
  if (!p) return `${INLINE_SITE_STYLE}${share}${SITE_TAGS}${webmcpTag}`;
  const { markdown, jsonLd, robots } = pageTags(p);
  const robotsTag = robots ? `<meta name="robots" content="${esc(robots)}">` : '';
  return `${followBookmark(p)}${INLINE_SITE_STYLE}${p.path === '/' ? landingHead : ''}${share}<link rel="alternate" type="text/markdown" href="${esc(markdown)}">${robotsTag}${SITE_TAGS}<script type="application/ld+json">${jsonLd}</script>${webmcpTag}`;
}

for (const p of pages) {
  const file = join(DIST, p.path === '/' ? 'assets/head.json' : `assets/head${p.path}.json`);
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, JSON.stringify(pageTags(p)));
}

const bodiesDir = join(SITE, 'content/bodies');
const byFile = new Map(pages.map(p => [htmlOf(p.path), p]));
let prepainted = 0;
for (const f of readdirSync(DIST, { recursive: true, encoding: 'utf8' }).filter(f => f.endsWith('.html'))) {
  const rel = f.split('\\').join('/');
  const text = readFileSync(join(DIST, f), 'utf8');
  if (text.includes('<meta http-equiv="refresh"') || text.includes(PREPAINT)) continue;
  const page = byFile.get(rel);
  const relMd = page ? mdPath(page.path) : '';
  const absMd = page ? mdUrl(page) : '';
  const bodyFile = page ? join(bodiesDir, `${page.route}.html`) : '';
  const bodyHtml = bodyFile && existsSync(bodyFile) ? readFileSync(bodyFile, 'utf8') : '';
  const withBody = bodyHtml
    ? text.replace('<div data-testid="article-body"></div>', () => `<div data-testid="article-body">${bodyHtml}</div>`)
    : text;
  const patched = withBody
    .replace(/(<select\b[^>]*?)\s+role="combobox"/g, '$1')
    .replaceAll(absMd ? `href="${esc(absMd)}"` : '\0', relMd ? `href="${esc(relMd)}"` : '\0')
    .replace(/<link rel="icon" href="[^"]*">/, FAVICON)
    .replace('<meta charset="utf-8">', `<meta charset="utf-8">${PREPAINT}`)
    .replace('</head>', `${headFor(page)}</head>`);
  writeFileSync(join(DIST, f), patched);
  prepainted++;
}

const SIGNAL = 'Content-Signal: search=yes, ai-input=yes, ai-train=yes';
const CRAWLERS: [string, string[]][] = [
  ['OpenAI', ['GPTBot', 'OAI-SearchBot', 'ChatGPT-User']],
  ['Anthropic', ['ClaudeBot', 'Claude-User', 'Claude-SearchBot']],
  ['Perplexity', ['PerplexityBot', 'Perplexity-User']],
  ['Google and Apple usage-control tokens', ['Google-Extended', 'Applebot-Extended']],
  ['Other AI data crawlers', ['CCBot', 'Meta-ExternalAgent', 'Amazonbot', 'Bytespider']],
];
const crawler = (agent: string) => `User-agent: ${agent}\n${SIGNAL}\nAllow: /\n`;
writeFileSync(
  join(DIST, 'robots.txt'),
  [
    `# Content signals express how ${site.name} content may be used after access.\n# search: building a search index and returning links or excerpts.\n# ai-input: retrieval and grounding for AI-generated answers.\n# ai-train: training or fine-tuning AI models.\n`,
    crawler('*'),
    ...CRAWLERS.map(([owner, agents]) => `# ${owner}\n${agents.map(crawler).join('\n')}`),
    ...(ORIGIN ? [`Sitemap: ${ORIGIN}/sitemap.xml\n`] : []),
  ].join('\n'),
);

checkSitemapSectionTypes(latestPages.map(p => p.section));
const parentOf = (p: Page) => latestPages.filter(q => q.path !== '/' && q.path !== '/docs' && p.path.startsWith(`${q.path}/`)).sort((a, b) => b.path.length - a.path.length)[0];
const start = latestPages.find(p => p.path === '/docs/start');
const startSite = latestPages.find(p => p.path === '/docs/start-site');
const game = latestPages.find(p => p.path === '/docs/learn/games');
const WEB_GUIDE_PAGES = new Set(['/docs/learn/data-on-the-web', '/docs/learn/browser-interactions', '/docs/reference/elements', '/docs/reference/web', '/docs/reference/game-input']);
function prerequisites(p: Page): string {
  const parent = parentOf(p);
  if (parent) return `[${parent.title}](${mdUrl(parent)})`;
  if (game && (p.path === '/docs/learn/games-3d' || p.path === '/docs/learn/aseprite')) return `[${game.title}](${mdUrl(game)})`;
  if (startSite && WEB_GUIDE_PAGES.has(p.path)) return `[${startSite.title}](${mdUrl(startSite)})`;
  if (!start || ['Home', 'Get started', 'For AI agents'].includes(p.section)) return 'None';
  return `[${start.title}](${mdUrl(start)})`;
}
const llms = siteOverview(latestPages, ORIGIN, site, archivedVersions);
for (const file of ['llms.txt', 'assets/llms.txt']) writeFileSync(join(DIST, file), llms);
for (const archived of archivedVersions) {
  const versionPages = pages.filter(p => versionOf(p) === archived.id);
  const out = join(DIST, 'docs', archived.id, 'llms.txt');
  mkdirSync(dirname(out), { recursive: true });
  writeFileSync(out, versionOverview(versionPages, ORIGIN, site, archived));
}

const SITEMAP_SUMMARY = "A page index for agents: each page's Markdown URL, its type, the date it last changed, a summary, and what to read before it.";
writeFileSync(
  join(DIST, 'sitemap.md'),
  `# ${site.name} sitemap\n\n${SITEMAP_SUMMARY} [llms.txt](${ORIGIN}/llms.txt) lists the same pages without the extra fields.\n\n${bySection(latestPages, mdUrl, p => ` | Type: ${SITEMAP_SECTION_TYPES[p.section]} | Lastmod: ${p.updated || 'unknown'} | Summary: ${p.description} | Prerequisites: ${prerequisites(p)}`)}\n`
);

writeFileSync(
  join(DIST, '404.md'),
  `# Page not found\n\nNo page has this path. The pages are listed in [llms.txt](${ORIGIN}/llms.txt), and the home page is [${site.name}](${ORIGIN}/).\n`
);

const distAllFiles = readdirSync(DIST, { recursive: true, encoding: 'utf8' }).map(f => f.split('\\').join('/'));
const rootAssets = distAllFiles.filter(f => /\.(js|css)$/.test(f) && !f.startsWith('assets/'));
const hashedScripts = distAllFiles.filter(f => /^assets\/[^/]+\.[0-9a-f]{12}\.js$/.test(f));
const routesJsonPath = join(DIST, 'routes.json');
const existingRoutes = existsSync(routesJsonPath) ? JSON.parse(readFileSync(routesJsonPath, 'utf8')) : { routes: [], files: {} };
const routeFiles: Record<string, string> = { ...(existingRoutes.files ?? {}), webmcp: webmcpFile, ...hashedFonts };
for (const asset of [...rootAssets, ...hashedScripts]) {
  if (!Object.values(routeFiles).includes(asset)) routeFiles[asset] = asset;
}
writeFileSync(routesJsonPath, `${JSON.stringify({ ...existingRoutes, files: routeFiles }, null, 2)}\n`);

const CACHE_CONTENT_NAMED = '  Cache-Control: public, max-age=31536000, immutable';
const fontAssets = Object.values(hashedFonts);

writeFileSync(
  join(DIST, '_headers'),
  [
    '# Generated by tools/postbuild.ts. Do not edit.',
    '# Every page names the Markdown index, and the sitemap when the build wrote one, for an agent that fetches the HTML.',
    '/*',
    `  Link: </llms.txt>; rel="llms-txt"${ORIGIN ? ', </sitemap.xml>; rel="sitemap"' : ''}`,
    '  X-Llms-Txt: /llms.txt',
    `  Origin-Trial: ${site.webmcpOriginTrialToken}`,
    '/*.md',
    '  Content-Type: text/markdown; charset=utf-8',
    '/*.js',
    CACHE_CONTENT_NAMED,
    '/*.css',
    CACHE_CONTENT_NAMED,
    '/assets/*',
    '  ! Cache-Control',
    '/assets/markdown/*',
    '  X-Robots-Tag: noindex',
    ...hashedScripts.flatMap(f => [`/${f}`, CACHE_CONTENT_NAMED]),
    ...fontAssets.flatMap(f => [`/${f}`, CACHE_CONTENT_NAMED]),
    ...(ORIGIN ? ['/.well-known/ard.json', '/.well-known/ai-catalog.json'].flatMap(path => [path, '  Content-Type: application/ai-catalog+json']) : []),
    ...archivedVersions.flatMap(v => [`/docs/${v.id}/*`, '  X-Robots-Tag: noindex']),
    ...pages.flatMap(p => [p.path, '  Content-Type: text/html; charset=utf-8']),
  ].join('\n') + '\n'
);

if (ORIGIN) {
  writeFileSync(
    join(DIST, 'sitemap.xml'),
    `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${latestPages.map(p => `  <url><loc>${esc(ORIGIN + p.path)}</loc>${p.updated ? `<lastmod>${p.updated}</lastmod>` : ''}</url>`).join('\n')}\n</urlset>\n`
  );

  const host = new URL(ORIGIN).host;
  const entry = (name: string, displayName: string, type: string, url: string, description: string, representativeQueries: string[]) =>
    ({ identifier: `urn:air:${host}:docs:${name}`, displayName, type, url, description, representativeQueries });
  const agents = latestPages.find(p => p.path === '/docs/agents');
  const catalog = {
    specVersion: '1.0',
    host: { displayName: site.name },
    entries: [
      entry('llms-txt', `${site.name} index`, 'text/plain', `${ORIGIN}/llms.txt`, site.description, ['How do I build a website with Exact?', 'What is Contract?', 'Which platforms does Exact run on?']),
      entry('sitemap', `${site.name} sitemap`, 'text/markdown', `${ORIGIN}/sitemap.md`, SITEMAP_SUMMARY, ['Which page do I read before building an app-owned module?', 'Which docs pages changed recently?']),
      ...(agents ? [entry('agents', agents.title, 'text/markdown', mdUrl(agents), agents.description, ['How do I give my coding agent the Exact docs?', 'How can an agent read a docs page as Markdown?'])] : []),
      {
        ...entry('docs', `${site.name} MCP server`, 'application/mcp-server-card+json', `${ORIGIN}${SERVER_CARD_PATH}`, SERVER.description, ['Which Exact docs page answers my question?', 'How do I read an Exact docs page as Markdown?']),
        identifier: `urn:air:${host}:mcp:docs`,
      },
    ],
  };
  mkdirSync(join(DIST, '.well-known'), { recursive: true });
  for (const file of ['ard.json', 'ai-catalog.json']) writeFileSync(join(DIST, '.well-known', file), `${JSON.stringify(catalog, null, 2)}\n`);
}

console.log(`${DIST}: head (favicon, stored choices, SEO/OG, Markdown link, JSON-LD, WebMCP) on ${prepainted} pages, each page's Markdown link and JSON-LD in assets/head, _redirects (${rules.filter(rule => !rule.startsWith('#')).length} rules), _headers, ${pages.length} .md pages and 404.md, ${Object.keys(redirects).length} moved-page fallbacks, robots.txt, llms.txt, sitemap.md${ORIGIN ? ', sitemap.xml, .well-known/ard.json and .well-known/ai-catalog.json' : ''}`);
if (!ORIGIN) console.log('  no origin: set it in constants/site.ts (or SITE_ORIGIN) for sitemap.xml, the agent catalog, canonical links and JSON-LD URLs');
