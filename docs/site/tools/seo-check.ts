import { existsSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { ogSiteName, ogTitle, site } from '../constants/site.ts';
import { LATEST_VERSION } from '../constants/versions.ts';

// Checks what tools/postbuild.ts wrote into dist against schema.org's types and Google's structured-data
// rules (developers.google.com/search/docs/appearance/structured-data): every page's JSON-LD, its canonical
// link, robots.txt and sitemap.xml. Exits 1 on the first build that breaks one.

const SITE = resolve(import.meta.dir, '..');
const DIST = resolve(SITE, process.argv[2] ?? 'dist');
const ORIGIN = site.origin;
const SHARE_IMAGE = site.shareImage;
const ICONS = ['favicon.svg', 'favicon-48x48.png', 'favicon-32x32.png', 'favicon-16x16.png', 'apple-touch-icon.png'].map(f => `/assets/favicons/${f}`);
type Page = { version?: string; path: string; title: string; headTitle: string; description: string; updated: string };
const SEARCH_TITLE_MAX_PX = 600;
const ARIAL_20PX_WIDTHS: [number, string][] = [
  [3.818, "'"],
  [4.443, 'ijl‘’'],
  [5.195, '|'],
  [5.557, ' !,./:;I[\\]ft'],
  [6.66, '()-`r“”'],
  [6.68, '{}'],
  [7.1, '"'],
  [7.783, '*'],
  [9.385, '^'],
  [10, 'Jcksvxyz'],
  [11.123, '#$0123456789?L_abdeghnopqu–'],
  [11.68, '+<=>~'],
  [12.217, 'FTZ'],
  [13.34, '&ABEKPSVXY'],
  [14.443, 'CDHNRUw'],
  [15.557, 'GOQ'],
  [16.66, 'Mm'],
  [17.783, '%'],
  [18.877, 'W'],
  [20, '—…'],
  [20.303, '@'],
];
const arialWidth = new Map(ARIAL_20PX_WIDTHS.flatMap(([width, chars]) => [...chars].map(char => [char, width] as const)));
const searchTitleWidth = (title: string) => Math.round([...title].reduce((sum, char) => sum + (arialWidth.get(char) ?? arialWidth.get('W')!), 0));
const ENTITIES: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', '#39': "'" };
const unescapeHtml = (text: string) => text.replace(/&(amp|lt|gt|quot|#39);/g, (_, name: string) => ENTITIES[name]);
const pages: Page[] = JSON.parse(readFileSync(join(SITE, 'content/pages.json'), 'utf8'));

const problems: string[] = [];
const fail = (where: string, what: string) => problems.push(`${where}: ${what}`);
const ISO_DATE = /^\d{4}-\d{2}-\d{2}$/;
const ISO_DATE_TIME = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})$/;
const absolute = (where: string, field: string, value: unknown) => {
  if (typeof value !== 'string' || !value.startsWith(`${ORIGIN}/`)) fail(where, `${field} is ${JSON.stringify(value)}, not a URL under ${ORIGIN}/`);
};
const text = (where: string, field: string, value: unknown, max = Infinity) => {
  if (typeof value !== 'string' || !value.trim()) fail(where, `${field} is missing or empty`);
  else if (value.length > max) fail(where, `${field} is ${value.length} characters, over ${max}`);
};
const https = (where: string, field: string, value: unknown) => {
  if (typeof value !== 'string' || !URL.canParse(value) || new URL(value).protocol !== 'https:') fail(where, `${field} is ${JSON.stringify(value)}, not an https URL`);
};

type Node = Record<string, unknown>;
const RULES: Record<string, (where: string, node: Node) => void> = {
  WebSite(where, node) {
    text(where, 'WebSite.name', node.name);
    text(where, 'WebSite.keywords', node.keywords);
    if (ORIGIN) for (const field of ['@id', 'url']) absolute(where, `WebSite.${field}`, node[field]);
  },
  TechArticle(where, node) {
    text(where, 'TechArticle.headline', node.headline, 110);
    text(where, 'TechArticle.description', node.description);
    if (node.dateModified !== undefined && (typeof node.dateModified !== 'string' || !ISO_DATE_TIME.test(node.dateModified))) fail(where, `TechArticle.dateModified ${JSON.stringify(node.dateModified)} is not an ISO 8601 date and time with a timezone`);
    if (ORIGIN) absolute(where, 'TechArticle.url', node.url);
    if (ORIGIN && node.image !== ORIGIN + SHARE_IMAGE) fail(where, `TechArticle.image is ${JSON.stringify(node.image)}, not the og:image ${ORIGIN}${SHARE_IMAGE}`);
  },
  Organization(where, node) {
    https(where, 'Organization.@id', node['@id']);
    text(where, 'Organization.name', node.name);
    https(where, 'Organization.url', node.url);
    const logo = node.logo as Node | undefined;
    if (logo?.['@type'] !== 'ImageObject') fail(where, 'Organization.logo is not an ImageObject');
    https(where, 'Organization.logo.url', logo?.url);
    text(where, 'Organization.description', node.description);
    if (!Array.isArray(node.sameAs) || !node.sameAs.length) fail(where, 'Organization.sameAs is not a list of URLs');
    else node.sameAs.forEach((url, i) => https(where, `Organization.sameAs[${i}]`, url));
    if ((node.contactPoint as Node | undefined)?.['@type'] !== 'ContactPoint') fail(where, 'Organization.contactPoint is not a ContactPoint');
    if ((node.address as Node | undefined)?.['@type'] !== 'PostalAddress') fail(where, 'Organization.address is not a PostalAddress');
  },
  BreadcrumbList(where, node) {
    const items = node.itemListElement;
    if (!Array.isArray(items) || items.length < 2) return fail(where, 'BreadcrumbList has fewer than 2 items');
    items.forEach((item: Node, i) => {
      if (item['@type'] !== 'ListItem') fail(where, `item ${i + 1} is not a ListItem`);
      if (item.position !== i + 1) fail(where, `item ${i + 1} has position ${item.position}`);
      text(where, `item ${i + 1} name`, item.name);
      if (i < items.length - 1 || item.item !== undefined) absolute(where, `item ${i + 1} item`, item.item);
    });
  },
};
const REFERENCES: Record<string, Record<string, string>> = {
  WebSite: { publisher: 'Organization' },
  TechArticle: { author: 'Organization', publisher: 'Organization', isPartOf: 'WebSite' },
};
const LIGHTHOUSE_VAGUE_LINK_TEXTS = new Set(['click here', 'click this', 'go', 'here', 'information', 'learn more', 'more', 'more info', 'more information', 'right here', 'read more', 'see more', 'start', 'this']);
const vagueLinks = (html: string) =>
  [...html.matchAll(/<a\b([^>]*)>([\s\S]*?)<\/a>/g)].flatMap(([, attrs, inner]) => {
    const href = attrs.match(/\bhref="([^"]*)"/)?.[1];
    if (!href || href.startsWith('#') || /^(javascript|mailto):/i.test(href) || /\brel="[^"]*\bnofollow\b/.test(attrs)) return [];
    const text = inner.replace(/<[^>]*>/g, '').replace(/\s+/g, ' ').trim().toLowerCase();
    return LIGHTHOUSE_VAGUE_LINK_TEXTS.has(text) ? [`"${text}" to ${href}`] : [];
  });

type Crumb = { name: string; href?: string; current: boolean };
const pageCrumbs = (html: string): Crumb[] | undefined => {
  const nav = html.match(/<nav\b[^>]*\baria-label="Breadcrumb"[^>]*>([\s\S]*?)<\/nav>/)?.[1];
  if (nav === undefined) return undefined;
  return [...nav.matchAll(/<(a|div|span)\b([^>]*)\bdata-testid="crumb-([^"]*)"([^>]*)>/g)].map(m => ({
    name: unescapeHtml(nav.slice(m.index + m[0].length).match(/^(?:<[^>]*>|\s)*([^<]*)/)![1].trim()),
    href: m[1] === 'a' ? (m[2] + m[4]).match(/\bhref="([^"]*)"/)?.[1] : undefined,
    current: m[3] === 'current',
  }));
};
const breadcrumbProblems = (path: string, html: string, nodes: Node[]): string[] => {
  const crumbs = pageCrumbs(html);
  const list = nodes.find(node => node['@type'] === 'BreadcrumbList')?.itemListElement as Node[] | undefined;
  if (!crumbs) return list ? ['a BreadcrumbList, but no breadcrumbs on the page'] : [];
  const current = crumbs.find(c => c.current);
  const expected = [...crumbs.filter(c => c.href !== undefined).map(c => ({ name: c.name, item: ORIGIN + c.href })), { name: current?.name, item: ORIGIN + path }];
  const actual = (list ?? []).map(item => ({ name: item.name, item: item.item }));
  const show = (items: { name: unknown; item: unknown }[]) => items.map(i => `${i.name} (${i.item})`).join(' › ');
  const problems: string[] = [];
  if (JSON.stringify(actual) !== JSON.stringify(expected)) problems.push(`BreadcrumbList is ${show(actual)}, not the page's linked breadcrumbs and the page: ${show(expected)}`);
  for (const url of new Set(expected.map(i => i.item))) if (expected.filter(i => i.item === url).length > 1) problems.push(`two breadcrumbs link ${url}`);
  if (crumbs[0]?.href !== '/docs') problems.push(`breadcrumbs start with ${crumbs[0]?.name}, not a link to the docs home page`);
  return problems;
};

const versionOf = (p: Page) => p.version ?? LATEST_VERSION;
const isArchived = (p: Page) => versionOf(p) !== LATEST_VERSION;
const latestPages = pages.filter(p => !isArchived(p));
const pathsByTitle = new Map<string, string[]>();
for (const p of pages) {
  const file = join(DIST, p.path === '/' ? 'index.html' : `${p.path.slice(1)}/index.html`);
  if (!existsSync(file)) { fail(p.path, 'no prerendered page'); continue; }
  const html = readFileSync(file, 'utf8');
  const blocks = [...html.matchAll(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/g)].map(m => m[1]);
  if (blocks.length !== 1) { fail(p.path, `${blocks.length} JSON-LD blocks, not 1`); continue; }
  let data: Node;
  try { data = JSON.parse(blocks[0]); } catch (e) { fail(p.path, `JSON-LD does not parse: ${(e as Error).message}`); continue; }
  if (data['@context'] !== 'https://schema.org') fail(p.path, `@context is ${JSON.stringify(data['@context'])}`);
  const nodes = (Array.isArray(data['@graph']) ? data['@graph'] : [data]) as Node[];
  for (const node of nodes) {
    const type = node['@type'] as string;
    const rule = RULES[type];
    if (!rule) fail(p.path, `@type ${JSON.stringify(type)} is not one this site uses`);
    else rule(p.path, node);
  }
  const idOf: Record<string, unknown> = {};
  for (const type of ['Organization', 'WebSite']) {
    const found = nodes.filter(node => node['@type'] === type);
    if (found.length !== 1) fail(p.path, `${found.length} ${type} nodes, not 1`);
    idOf[type] = found[0]?.['@id'];
  }
  for (const node of nodes)
    for (const [field, type] of Object.entries(REFERENCES[node['@type'] as string] ?? {}))
      if (!idOf[type] || (node[field] as Node | undefined)?.['@id'] !== idOf[type]) fail(p.path, `${node['@type']}.${field} is not the ${type}'s @id`);
  const main = nodes[0];
  const shown = main.headline ?? main.name;
  if (p.path !== '/' && p.path !== '/docs' && shown !== p.title) fail(p.path, `headline ${JSON.stringify(shown)} is not the page title`);
  for (const href of ICONS) if (!html.includes(` href="${href}"`)) fail(p.path, `no link to ${href}`);
  if (!html.includes(`<meta property="og:locale" content="${site.locale}">`)) fail(p.path, 'no og:locale');
  const expectedSiteName = ogSiteName(p.path);
  const ogSiteNames = [...html.matchAll(/<meta property="og:site_name" content="([^"]*)"/g)].map(m => unescapeHtml(m[1]));
  if (ogSiteNames.length !== 1 || ogSiteNames[0] !== expectedSiteName) fail(p.path, `og:site_name is ${JSON.stringify(ogSiteNames)}, not one ${JSON.stringify(expectedSiteName)}`);
  const expectedShareTitle = ogTitle(p.path, p.headTitle);
  for (const tag of ['property="og:title"', 'name="twitter:title"']) {
    const values = [...html.matchAll(new RegExp(`<meta ${tag} content="([^"]*)"`, 'g'))].map(m => unescapeHtml(m[1]));
    if (values.length !== 1 || values[0] !== expectedShareTitle) fail(p.path, `${tag} is ${JSON.stringify(values)}, not one ${JSON.stringify(expectedShareTitle)}`);
  }
  const headJsonPath = join(DIST, p.path === '/' ? 'assets/head.json' : `assets/head${p.path}.json`);
  if (!existsSync(headJsonPath)) fail(p.path, 'no assets/head JSON');
  else if (JSON.parse(readFileSync(headJsonPath, 'utf8')).siteName !== expectedSiteName) fail(p.path, `assets/head JSON siteName is not ${JSON.stringify(expectedSiteName)}`);
  const ogUrls = [...html.matchAll(/<meta property="og:url" content="([^"]*)"/g)].map(m => m[1]);
  if (ORIGIN && (ogUrls.length !== 1 || ogUrls[0] !== ORIGIN + p.path)) fail(p.path, `og:url is ${JSON.stringify(ogUrls)}, not one ${ORIGIN + p.path}`);
  const title = unescapeHtml(html.match(/<title[^>]*>([^<]*)<\/title>/)?.[1] ?? '');
  const titleKey = `${versionOf(p)}\0${title}`;
  pathsByTitle.set(titleKey, [...(pathsByTitle.get(titleKey) ?? []), p.path]);
  const hasNoindex = html.includes('<meta name="robots" content="noindex, follow">');
  if (isArchived(p) && !hasNoindex) fail(p.path, 'archived page has no <meta name="robots" content="noindex, follow">');
  if (!isArchived(p) && /<meta name="robots"[^>]*noindex/i.test(html)) fail(p.path, 'latest page has a noindex robots meta tag');
  const titleWidth = searchTitleWidth(title);
  if (titleWidth > SEARCH_TITLE_MAX_PX) fail(p.path, `title ${JSON.stringify(title)} is ${titleWidth} px wide at 20 px Arial, over ${SEARCH_TITLE_MAX_PX}; write a shorter one in headTitles in constants/navigation.ts`);
  if (!html.includes(`<meta name="twitter:site" content="${site.twitterSite}">`)) fail(p.path, 'no twitter:site');
  if (!html.includes('<link rel="llms-txt" href="/llms.txt">')) fail(p.path, 'no llms-txt link');
  const noAlt = [...html.matchAll(/<img\b[^>]*>/g)].filter(([tag]) => !/\salt(?=[\s=/>])/.test(tag) && !/\saria-hidden="true"/.test(tag)).length;
  if (noAlt) fail(p.path, `${noAlt} <img> with no alt attribute that screen readers see; give each alt text, or alt="" if it only decorates, as Lighthouse's image-alt audit asks`);
  if (ORIGIN) for (const tag of ['property="og:image"', 'property="og:image:url"', 'property="og:image:secure_url"', 'name="twitter:image"']) if (!html.includes(`<meta ${tag} content="${ORIGIN}${SHARE_IMAGE}"`)) fail(p.path, `no ${tag} for ${SHARE_IMAGE}`);
  for (const link of vagueLinks(html)) fail(p.path, `link ${link} does not say where it goes; Lighthouse's link-text audit fails it, so name the target in the link`);
  const canonicals = [...html.matchAll(/<link rel="canonical" href="([^"]*)"/g)].map(m => m[1]);
  if (ORIGIN && (canonicals.length !== 1 || canonicals[0] !== ORIGIN + p.path)) fail(p.path, `canonical is ${JSON.stringify(canonicals)}, not one ${ORIGIN + p.path}`);
  if (!ORIGIN && canonicals.length) fail(p.path, 'a canonical link without an origin');
  if (ORIGIN) for (const problem of breadcrumbProblems(p.path, html, nodes)) fail(p.path, problem);
}
for (const [key, paths] of pathsByTitle) if (paths.length > 1) fail(paths.join(', '), `${paths.length} pages share the title ${JSON.stringify(key.split('\0')[1])}; write one for each in headTitles in constants/navigation.ts`);

const DESCRIPTION_MIN = 40;
const WRITE_ONE = 'write one in constants/navigation.ts';
const pathsByDescription = new Map<string, string[]>();
for (const p of pages) {
  const descKey = `${versionOf(p)}\0${p.description}`;
  pathsByDescription.set(descKey, [...(pathsByDescription.get(descKey) ?? []), p.path]);
}
for (const [key, paths] of pathsByDescription) if (paths.length > 1) fail(paths.join(', '), `${paths.length} pages share the description ${JSON.stringify(key.split('\0')[1])}; ${WRITE_ONE} for each`);
for (const p of pages) {
  if (p.description.length < DESCRIPTION_MIN) fail(p.path, `description ${JSON.stringify(p.description)} is under ${DESCRIPTION_MIN} characters; ${WRITE_ONE}`);
  if (p.description.endsWith(':')) fail(p.path, `description ${JSON.stringify(p.description)} ends with a colon; ${WRITE_ONE}`);
}
const cutDescriptions = pages.filter(p => p.description.endsWith('…')).map(p => p.path);
if (cutDescriptions.length) console.warn(`seo-check: ${cutDescriptions.length} descriptions are cut short; ${WRITE_ONE} for each\n${cutDescriptions.map(p => `  ${p}`).join('\n')}`);

for (const file of [...ICONS, SHARE_IMAGE, '/favicon.ico']) if (!existsSync(join(DIST, file))) fail(file, 'missing');

const robots = existsSync(join(DIST, 'robots.txt')) ? readFileSync(join(DIST, 'robots.txt'), 'utf8') : '';
if (!/^User-agent: \*$/m.test(robots)) fail('robots.txt', 'missing, or no "User-agent: *"');
for (const group of robots.split(/\n(?=User-agent: )/).filter(g => g.startsWith('User-agent: ')))
  if (!/^Content-Signal: search=(yes|no), ai-input=(yes|no), ai-train=(yes|no)$/m.test(group)) fail('robots.txt', `no content signal for "${group.split('\n')[0]}"`);
const sitemapPath = join(DIST, 'sitemap.xml');
if (ORIGIN) {
  if (!robots.includes(`Sitemap: ${ORIGIN}/sitemap.xml`)) fail('robots.txt', 'does not name the sitemap');
  if (!existsSync(sitemapPath)) fail('sitemap.xml', 'missing');
  else {
    const xml = readFileSync(sitemapPath, 'utf8');
    if (!xml.includes('xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"')) fail('sitemap.xml', 'no sitemap namespace');
    const locs = [...xml.matchAll(/<loc>([^<]*)<\/loc>/g)].map(m => m[1]);
    const expected = latestPages.map(p => ORIGIN + p.path);
    for (const url of expected) if (!locs.includes(url)) fail('sitemap.xml', `missing ${url}`);
    for (const url of locs) if (!expected.includes(url)) fail('sitemap.xml', `lists ${url}, which is no page`);
    for (const m of xml.matchAll(/<lastmod>([^<]*)<\/lastmod>/g)) if (!ISO_DATE.test(m[1])) fail('sitemap.xml', `lastmod ${m[1]} is not an ISO 8601 date`);
  }
} else if (existsSync(sitemapPath)) fail('sitemap.xml', 'written without an origin');

if (problems.length) {
  console.error(`seo-check: ${problems.length} problems\n${problems.map(p => `  ${p}`).join('\n')}`);
  process.exit(1);
}
console.log(`seo-check: ${pages.length} pages' descriptions, JSON-LD, favicons, share image${ORIGIN ? ', canonical links, robots.txt and sitemap.xml' : ' and robots.txt'} are valid${ORIGIN ? '' : ' (no origin yet: URLs, canonical links and sitemap.xml not checked)'}`);
