import { expect, test } from 'bun:test';
import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import {
  headTitles as latestHeadTitles,
  sections as latestSections,
  tabs as latestTabs,
} from '../constants/navigation.ts';
import { site as siteConfig } from '../constants/site.ts';
import {
  LATEST_VERSION,
  resolveArchivedIndexAlias,
  resolveLatestAlias,
  slugFromPath,
  versionOfPath,
  type ArchivedVersion,
} from '../constants/versions.ts';
import { siteOverview, versionOverview } from '../tools/page-lists.ts';
import {
  defaultVersionLabel,
  findLastCommitForVersion,
  localMarkdownImages,
  snapshotVersion,
  stripArchivedNavigation,
  updateVersionsRegistrySource,
  versionIdProblems,
} from '../tools/snapshot-version.ts';
import createWorker from '../worker/index.ts';

const SITE = resolve(import.meta.dir, '..');
const EXACT2: ArchivedVersion = { id: 'exact2', label: 'Exact 2', archived: true, commit: 'e2'.repeat(20) };
const BLOB = 'https://github.com/expo/exact/blob';

test('version path helpers classify latest vs archived paths and resolve aliases', () => {
  expect(versionOfPath('/', [EXACT2])).toBe(LATEST_VERSION);
  expect(versionOfPath('/docs', [EXACT2])).toBe(LATEST_VERSION);
  expect(versionOfPath('/docs/start', [EXACT2])).toBe(LATEST_VERSION);
  expect(versionOfPath('/docs/exact2', [EXACT2])).toBe('exact2');
  expect(versionOfPath('/docs/exact2/start', [EXACT2])).toBe('exact2');
  expect(versionOfPath('/docs/exact20/start', [EXACT2])).toBe(LATEST_VERSION);

  expect(slugFromPath('/', LATEST_VERSION)).toBe('');
  expect(slugFromPath('/docs', LATEST_VERSION)).toBe('');
  expect(slugFromPath('/docs/start', LATEST_VERSION)).toBe('/start');
  expect(slugFromPath('/docs/recipes/website', LATEST_VERSION)).toBe('/recipes/website');
  expect(slugFromPath('/docs/exact2', 'exact2')).toBe('');
  expect(slugFromPath('/docs/exact2/recipes/website', 'exact2')).toBe('/recipes/website');

  expect(resolveLatestAlias('/docs/latest')).toBe('/docs');
  expect(resolveLatestAlias('/docs/latest/recipes/website')).toBe('/docs/recipes/website');
  expect(resolveLatestAlias('/docs/start')).toBeNull();
  expect(resolveArchivedIndexAlias('/docs/exact2', [EXACT2])).toBe('/docs/exact2/start');
  expect(resolveArchivedIndexAlias('/docs/exact2/start', [EXACT2])).toBeNull();
  expect(defaultVersionLabel('exact2')).toBe('Exact 2');
});

test('a version id starts with a letter, and no two ids give the same route prefix', () => {
  expect(versionIdProblems(['exact2', 'exact3', 'exact-4'])).toEqual([]);
  expect(versionIdProblems(['2'])).toEqual(['Invalid version id "2": start with a lowercase letter, then use lowercase letters, digits, and hyphens.']);
  expect(versionIdProblems(['-exact2', 'Exact2'])).toHaveLength(2);
  expect(versionIdProblems(['exact2', 'exact-2'])).toEqual(['Version ids "exact2" and "exact-2" both prefix their routes with "exact2", so their pages would collide.']);
  expect(versionIdProblems(['exact2', 'exact2'])).toHaveLength(1);
});

test('siteOverview keeps /llms.txt latest-only and adds one footnote line only when archived versions exist', () => {
  const latestPages = [
    { path: '/docs/start', title: 'Start here', source: 'start-here.md', section: 'Get started', description: 'Build an app with Exact.' },
  ];
  const archivedPages = [
    { path: '/docs/exact2/start', title: 'Start here', source: 'start-here.md', section: 'Get started', description: 'Build an app with Exact 2.' },
  ];

  const withoutArchived = siteOverview(latestPages, 'https://exact.expo.dev', { name: 'Exact Docs', description: 'Docs.' }, []);
  expect(withoutArchived).not.toContain('Archived versions:');
  expect(withoutArchived).not.toContain('/docs/exact2/');

  const withArchived = siteOverview(latestPages, 'https://exact.expo.dev', { name: 'Exact Docs', description: 'Docs.' }, [EXACT2]);
  const footnoteLines = withArchived.split('\n').filter(line => line.startsWith('Archived versions:'));
  expect(footnoteLines).toEqual(['Archived versions: [Exact 2](https://exact.expo.dev/docs/exact2/llms.txt).']);
  expect(withArchived).not.toContain('/docs/exact2/start.md');

  const archivedLlms = versionOverview(archivedPages, 'https://exact.expo.dev', { name: 'Exact Docs' }, EXACT2);
  expect(archivedLlms).toContain('# Exact Docs (Exact 2, archived)');
  expect(archivedLlms).toContain('https://exact.expo.dev/llms.txt');
  expect(archivedLlms).toContain('https://exact.expo.dev/docs/exact2/start.md');
});

test('snapshotVersion copies public docs and recipes, strips site-only nav entries, and updates versions registry', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact-version-snapshot-'));
  try {
    const docsDir = join(root, 'docs');
    const siteDir = join(docsDir, 'site');
    mkdirSync(join(docsDir, 'recipes'), { recursive: true });
    mkdirSync(join(siteDir, 'constants'), { recursive: true });

    writeFileSync(join(docsDir, 'start-here.md'), '# Start here\n');
    writeFileSync(join(docsDir, 'diary.md'), '# Diary\n');
    writeFileSync(join(docsDir, 'issues.md'), '# Issues\n');
    writeFileSync(join(docsDir, 'recipes/website.md'), '# Recipe: a website\n');
    mkdirSync(join(siteDir, 'prompts/recipes'), { recursive: true });
    writeFileSync(join(siteDir, 'prompts/recipes.md'), '```prompt Frozen\nRead docs/{{SOURCE}}.\n```\n');
    writeFileSync(join(siteDir, 'prompts/recipes/website.md'), '```prompt Website\nRead docs/recipes/website.md.\n```\n');
    writeFileSync(join(siteDir, 'constants/versions.ts'), readFileSync(join(SITE, 'constants/versions.ts'), 'utf8'));

    const git = (...args: string[]) => execFileSync('git', args, { cwd: root, encoding: 'utf8' }).trim();
    git('init', '-q');
    git('config', 'user.name', 'Test');
    git('config', 'user.email', 'test@example.com');
    git('add', '-A');
    git('commit', '-q', '-m', 'exact2 docs');
    const head = git('rev-parse', 'HEAD');

    const sampleSections = [
      { title: 'Home', tab: 'home' as const, pages: [{ route: 'home', path: '/', source: 'site/pages/home.md', landing: true }] },
      { title: 'Get started', tab: 'home' as const, pages: [{ route: 'startHere', path: '/docs/start', source: 'start-here.md' }] },
      { title: 'Recipes', tab: 'home' as const, pages: [{ route: 'recipeWebsite', path: '/docs/recipes/website', source: 'recipes/website.md' }] },
      { title: 'Site', tab: 'home' as const, pages: [{ route: 'components', path: '/_components', source: 'site/fixtures/components.md', hidden: true }] },
      { title: 'For AI agents', tab: 'home' as const, pages: [{ route: 'agents', path: '/docs/agents', source: 'site/pages/agents.md' }] },
    ];
    const sampleHeadTitles = { '/docs': 'Documentation', '/docs/recipes/website': 'Recipe: website' };
    const sampleTabs = [
      { id: 'home' as const, title: 'Home', icon: 'symbol:icon.home' },
      { id: 'learn' as const, title: 'Learn', icon: 'symbol:icon.book' },
    ];

    const stripped = stripArchivedNavigation(sampleSections, sampleHeadTitles, sampleTabs);
    expect(stripped.sections.map(s => s.title)).toEqual(['Get started', 'Recipes']);
    expect(stripped.headTitles).toEqual({ '/docs/recipes/website': 'Recipe: website' });
    expect(stripped.tabs.map(t => t.id)).toEqual(['home']);

    const result = await snapshotVersion({
      id: 'exact2',
      label: 'Exact 2',
      docsDir,
      siteDir,
      sections: sampleSections,
      headTitles: sampleHeadTitles,
      tabs: sampleTabs,
      existingVersions: [],
    });

    expect(result.commit).toBe(head);
    expect(result.copiedTopLevel).toEqual(['start-here.md']);
    expect(result.copiedRecipes).toEqual(['website.md']);
    expect(result.copiedPrompts).toBe(true);
    expect(existsSync(join(docsDir, 'versions/exact2/start-here.md'))).toBe(true);
    expect(existsSync(join(docsDir, 'versions/exact2/recipes/website.md'))).toBe(true);
    expect(existsSync(join(docsDir, 'versions/exact2/prompts/recipes.md'))).toBe(true);
    expect(existsSync(join(docsDir, 'versions/exact2/prompts/recipes/website.md'))).toBe(true);
    expect(existsSync(join(docsDir, 'versions/exact2/diary.md'))).toBe(false);
    expect(existsSync(join(docsDir, 'versions/exact2/issues.md'))).toBe(false);
    expect(existsSync(join(docsDir, 'versions/exact2/navigation.ts'))).toBe(true);

    const frozenNav = readFileSync(join(docsDir, 'versions/exact2/navigation.ts'), 'utf8');
    expect(frozenNav).toContain('Generated by docs/site/tools/snapshot-version.ts');
    expect(frozenNav).not.toContain('site/pages/home.md');
    expect(frozenNav).not.toContain('site/fixtures/components.md');
    expect(frozenNav).not.toContain('site/pages/agents.md');

    const registry = readFileSync(join(siteDir, 'constants/versions.ts'), 'utf8');
    expect(registry).toContain(`{ id: "exact2", label: "Exact 2", archived: true, commit: "${head}" }`);
    expect(updateVersionsRegistrySource(registry, [])).toContain('export const archivedVersions: ArchivedVersion[] = [];');

    await expect(snapshotVersion({
      id: 'exact2',
      docsDir,
      siteDir,
      sections: sampleSections,
      headTitles: sampleHeadTitles,
      tabs: sampleTabs,
      existingVersions: [EXACT2],
    })).rejects.toThrow(/already exists/);

    await expect(snapshotVersion({
      id: 'latest',
      docsDir,
      siteDir,
      sections: sampleSections,
      headTitles: sampleHeadTitles,
      tabs: sampleTabs,
      existingVersions: [],
    })).rejects.toThrow(/reserved/);

    await expect(snapshotVersion({
      id: 'recipes',
      docsDir,
      siteDir,
      sections: sampleSections,
      headTitles: sampleHeadTitles,
      tabs: sampleTabs,
      existingVersions: [],
    })).rejects.toThrow(/reserved/);

    const rejected = (options: { id: string; nextVersion?: string }) => snapshotVersion({
      ...options,
      docsDir,
      siteDir,
      sections: sampleSections,
      headTitles: sampleHeadTitles,
      tabs: sampleTabs,
      existingVersions: [EXACT2],
    });
    await expect(rejected({ id: '2' })).rejects.toThrow('Invalid version id "2"');
    await expect(rejected({ id: 'exact3', nextVersion: '4' })).rejects.toThrow('Invalid --next version "4"');
    await expect(rejected({ id: 'exact-2' })).rejects.toThrow('Version ids "exact2" and "exact-2" both prefix their routes with "exact2"');
    await expect(rejected({ id: 'exact3', nextVersion: 'exact3' })).rejects.toThrow('is the version being archived');
    await expect(rejected({ id: 'exact3', nextVersion: 'exact2' })).rejects.toThrow('is already archived');
    expect(existsSync(join(docsDir, 'versions/exact-2'))).toBe(false);
    expect(existsSync(join(docsDir, 'versions/exact3'))).toBe(false);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('worker stamps X-Robots-Tag: noindex on archived paths on production host while serving archived Markdown and MCP pages', async () => {
  const HTML = { 'Content-Type': 'text/html; charset=utf-8' };
  const MARKDOWN = { 'Content-Type': 'text/markdown; charset=utf-8' };
  const PLAIN = { 'Content-Type': 'text/plain; charset=utf-8' };
  const FILES: Record<string, [string, Record<string, string>]> = {
    '/docs': ['docs home', HTML],
    '/docs.md': ['---\ntitle: "Exact Documentation"\n---\n# Exact Documentation\n', MARKDOWN],
    '/docs/start': ['latest start', HTML],
    '/docs/start.md': ['---\ntitle: "Start"\n---\n# Start\n', MARKDOWN],
    '/docs/exact2/start': ['exact2 start', HTML],
    '/docs/exact2/start.md': ['---\ntitle: "Start"\nversion: "exact2"\narchived: true\n---\n# Start\n', MARKDOWN],
    '/docs/exact2/llms.txt': ['# Exact Docs (Exact 2, archived)\n', PLAIN],
    '/404.md': ['# Page not found', MARKDOWN],
  };
  const REDIRECTS: Record<string, string> = {
    '/docs/latest': '/docs',
    '/docs/latest/': '/docs',
    '/docs/latest.md': '/docs.md',
    '/docs/latest/start': '/docs/start',
    '/docs/latest/start.md': '/docs/start.md',
    '/docs/exact2': '/docs/exact2/start',
    '/docs/exact2/': '/docs/exact2/start',
    '/docs/exact2.md': '/docs/exact2/start.md',
  };
  const worker = createWorker(['/docs', '/docs/start', '/docs/exact2/start'], ['exact2']);
  const env = {
    ASSETS: {
      async fetch(request: Request) {
        const { pathname, search } = new URL(request.url);
        if (Object.hasOwn(REDIRECTS, pathname)) return new Response(null, { status: 301, headers: { Location: `${REDIRECTS[pathname]}${search}` } });
        const [body, headers] = FILES[pathname] ?? [];
        if (body === undefined) return new Response('not found', { status: 404, headers: HTML });
        return new Response(body, { headers });
      },
    },
  };

  const prod = siteConfig.origin || 'https://exact.expo.dev';
  const latestRes = await worker.fetch(new Request(`${prod}/docs/start`), env);
  expect([latestRes.status, latestRes.headers.get('X-Robots-Tag')]).toEqual([200, null]);

  const archivedHtml = await worker.fetch(new Request(`${prod}/docs/exact2/start`), env);
  expect([archivedHtml.status, archivedHtml.headers.get('X-Robots-Tag')]).toEqual([200, 'noindex']);

  const archivedMd = await worker.fetch(new Request(`${prod}/docs/exact2/start`, { headers: { Accept: 'text/markdown' } }), env);
  expect([archivedMd.status, archivedMd.headers.get('Content-Type'), archivedMd.headers.get('X-Robots-Tag')]).toEqual([200, MARKDOWN['Content-Type'], 'noindex']);
  expect(await archivedMd.text()).toContain('archived: true');

  const archivedLlms = await worker.fetch(new Request(`${prod}/docs/exact2/llms.txt`), env);
  expect([archivedLlms.status, archivedLlms.headers.get('X-Robots-Tag')]).toEqual([200, 'noindex']);

  for (const [path, headers, location] of [
    ['/docs/exact2', {}, '/docs/exact2/start'],
    ['/docs/exact2/', {}, '/docs/exact2/start'],
    ['/docs/exact2.md', {}, '/docs/exact2/start.md'],
    ['/docs/exact2', { Accept: 'text/markdown' }, '/docs/exact2/start.md'],
  ] as [string, Record<string, string>, string][]) {
    const res = await worker.fetch(new Request(`${prod}${path}`, { headers }), env);
    expect([path, res.status, res.headers.get('Location'), res.headers.get('X-Robots-Tag')]).toEqual([path, 301, location, 'noindex']);
  }

  const latestRedirect = await worker.fetch(new Request(`${prod}/docs/latest`, { headers: { Accept: 'text/markdown' } }), env);
  expect([latestRedirect.status, latestRedirect.headers.get('Location')]).toEqual([301, '/docs.md']);

  const mcpCall = async (path: string) => {
    const response = await worker.fetch(new Request(`${prod}/mcp`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Accept: 'application/json' },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name: 'get_page_markdown', arguments: { path } } }),
    }), env);
    return (await response.json()).result.content[0].text as string;
  };
  expect(await mcpCall('/docs/exact2/start')).toContain('version: "exact2"');
  expect(await mcpCall('/docs/latest')).toContain('# Exact Documentation');
});

test('tools/gen.ts builds Latest and archived versions with version-scoped links, non-colliding routes, and Latest-only overview', async () => {
  const root = mkdtempSync(join(SITE, 'node_modules/.version-gen-'));
  const dir = join(root, 'docs/site');
  const write = (rel: string, content: string) => {
    const file = join(dir, rel);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, content);
  };
  try {
    for (const file of [
      '../constants/site.ts', '../markdown-fences.ts', '../tools/markdown-headings.ts', '../tools/markdown-check.ts',
      '../tools/gen.ts', '../tools/descriptions.ts', '../tools/headings.ts', '../tools/page-lists.ts', '../tools/prompts.ts',
      '../tools/public-hygiene.ts', '../tools/snapshot-version.ts', '../tools/render-blocks.ts', '../app.ts', '../constants/search.ts',
      '../constants/exact-contract.tmLanguage.json',
    ]) {
      const dest = resolve(dir, 'tests', file);
      mkdirSync(dirname(dest), { recursive: true });
      copyFileSync(resolve(import.meta.dir, file), dest);
    }
    write('constants/redirects.ts', 'export const redirects = {};\nexport const nonPageRules = [];\n');
    write('constants/versions.ts', updateVersionsRegistrySource(readFileSync(join(SITE, 'constants/versions.ts'), 'utf8'), [EXACT2]));
    write('constants/navigation.ts', `
export const agentRows = [];
export const searchSuggestions = [];
export const headTitles = { '/docs/guide': 'Latest Guide' };
export const tabs = [{ id: 'home', title: 'Home', icon: 'symbol:icon.home' }];
export const sections = [
  { title: 'Home', tab: 'home', pages: [{ route: 'home', path: '/', source: 'site/pages/home.md', landing: true, description: 'Exact documentation home page for building apps across every host.' }] },
  { title: 'Get started', tab: 'home', pages: [
    { route: 'startHere', path: '/docs/start', source: 'start-here.md', description: 'Build an app with Exact 3 and read the latest guide.' },
    { route: 'guide', path: '/docs/guide', source: 'guide.md', description: 'Latest guide covering Exact 3 architecture and patterns.' },
  ] },
];
`);
    write('pages/home.md', '# Exact Docs\n\nHome landing page for Exact.\n');
    write('../../contract/README.md', '# Contract\n');
    write('../start-here.md', '# Start here\n\nRead [the guide](guide.md) and [the CLI](../contract/README.md) next.\n\n{{START_PROMPT}}\n');
    write('../guide.md', '# Guide\n\nBack to [start](start-here.md).\n');
    write('prompts/guide.md', '```prompt Latest guide prompt\nUse Exact 3 docs/{{SOURCE}}.\n```\n');
    write('../versions/exact2/start-here.md', '# Start here\n\nRead [the Exact 2 guide](guide.md), [testing](testing.md#perf) and [the CLI](../contract/README.md#usage) next.\n\n{{START_PROMPT}}\n');
    write('../versions/exact2/testing.md', '# Testing\n\nArchived testing notes.\n');
    write('../versions/exact2/guide.md', '# Guide\n\nBack to [Exact 2 start](start-here.md).\n');
    write('../versions/exact2/prompts/guide.md', '```prompt Frozen exact2 prompt\nUse Exact 2 docs/{{SOURCE}} and docs/start-here.md.\n```\n');
    write('../versions/exact2/navigation.ts', `
export const tabs = [{ id: 'home', title: 'Home', icon: 'symbol:icon.home' }];
export const headTitles = { '/docs/guide': 'Exact 2 Guide' };
export const sections = [
  { title: 'Get started', tab: 'home', pages: [
    { route: 'startHere', path: '/docs/start', source: 'start-here.md', description: 'Build an app with Exact 2 and read the archived guide.' },
    { route: 'guide', path: '/docs/guide', source: 'guide.md', description: 'Archived guide covering Exact 2 architecture and patterns.' },
  ] },
];
`);
    write('app.contract', 'routes nav\n  // routes: generated by tools/gen.ts from constants/navigation.ts\n  // routes: end\n');

    const gen = Bun.spawnSync([process.execPath, 'tools/gen.ts'], { cwd: dir });
    expect(gen.stderr.toString()).toBe('');
    expect(gen.exitCode).toBe(0);

    const generatedPages = JSON.parse(readFileSync(join(dir, 'content/pages.json'), 'utf8')) as { version: string; path: string; route: string }[];
    expect(generatedPages.map(p => [p.version, p.path, p.route])).toEqual([
      ['latest', '/', 'home'],
      ['latest', '/docs/start', 'startHere'],
      ['latest', '/docs/guide', 'guide'],
      ['exact2', '/docs/exact2/start', 'exact2StartHere'],
      ['exact2', '/docs/exact2/guide', 'exact2Guide'],
    ]);

    const latestStart = readFileSync(join(dir, 'content/startHere.ts'), 'utf8');
    const exact2Start = readFileSync(join(dir, 'content/exact2StartHere.ts'), 'utf8');
    expect(latestStart).toContain('"href":"/docs/guide"');
    expect(latestStart).not.toContain('/docs/exact2/guide');
    expect(exact2Start).toContain('"href":"/docs/exact2/guide"');
    expect(exact2Start).not.toContain('"href":"/docs/guide"');
    expect(exact2Start).toContain('/docs/exact2/start.md');
    expect(exact2Start).not.toContain('https://github.com/expo/exact/blob/main/docs/start-here.md');
    const head = execFileSync('git', ['rev-parse', 'HEAD'], { cwd: dir, encoding: 'utf8' }).trim();
    expect(latestStart).toContain(`"href":"${BLOB}/${head}/contract/README.md"`);
    expect(exact2Start).toContain(`"href":"${BLOB}/${EXACT2.commit}/docs/testing.md#perf"`);
    expect(exact2Start).toContain(`"href":"${BLOB}/${EXACT2.commit}/contract/README.md#usage"`);
    expect(exact2Start).not.toContain(head);

    const latestGuideMd = readFileSync(join(dir, 'assets/markdown/guide.md'), 'utf8');
    const exact2GuideMd = readFileSync(join(dir, 'assets/markdown/exact2Guide.md'), 'utf8');
    expect(latestGuideMd).toContain('Use Exact 3 docs/guide.md.');
    // Local paths in a copied prompt refer to a checkout of the archived release.
    expect(exact2GuideMd).toContain('Use Exact 2 docs/guide.md and docs/start-here.md.');
    expect(exact2GuideMd).not.toContain('Use Exact 3');

    const navTs = readFileSync(join(dir, 'content/nav.ts'), 'utf8');
    expect(navTs).toContain('"id":"exact2"');
    expect(navTs).toContain('"fallback":"/docs/exact2/start"');
    expect(navTs).toContain('"latestSlugs":["/start","/guide"]');

    const overviewTs = readFileSync(join(dir, 'content/overview.ts'), 'utf8');
    expect(overviewTs).toContain('/docs/start.md');
    expect(overviewTs).not.toContain('/docs/exact2/start.md');
    expect(overviewTs).toContain('/docs/exact2/llms.txt');

    const { answer } = await import(pathToFileURL(join(dir, 'app.ts')).href);
    const moved = (url: string) => answer('resolveMoved', [url], {} as never, {} as never, {} as never);
    const aliased = (location: string) => ({ to: location, go: location, suggestions: [] });
    expect(await moved('/docs/latest/guide?ref=nav#part')).toEqual(aliased('/docs/guide?ref=nav#part'));
    expect(await moved('/docs/latest.md#part')).toEqual(aliased('/docs#part'));
    expect(await moved('/docs/exact2/?ref=nav')).toEqual(aliased('/docs/exact2/start?ref=nav'));
    expect(await moved('/docs/latest/guide')).toEqual(aliased('/docs/guide'));

    write('constants/navigation.ts', `
export const agentRows = [];
export const searchSuggestions = [];
export const headTitles = {};
export const tabs = [{ id: 'home', title: 'Home', icon: 'symbol:icon.home' }];
export const sections = [
  { title: 'Home', tab: 'home', pages: [{ route: 'home', path: '/', source: 'site/pages/home.md', landing: true, description: 'Exact documentation home page for building apps across every host.' }] },
  { title: 'Get started', tab: 'home', pages: [
    { route: 'startHere', path: '/docs/start', source: 'start-here.md', description: 'Build an app with Exact 3 and read the latest guide.' },
    { route: 'clash', path: '/docs/exact2/clash', source: 'guide.md', description: 'Colliding latest page under an archived version prefix.' },
  ] },
];
`);
    const clash = Bun.spawnSync([process.execPath, 'tools/gen.ts'], { cwd: dir });
    expect(clash.exitCode).toBe(1);
    expect(clash.stderr.toString()).toContain('collides with archived version "exact2"');

    write('constants/navigation.ts', `
export const agentRows = [];
export const searchSuggestions = [];
export const headTitles = {};
export const tabs = [{ id: 'home', title: 'Home', icon: 'symbol:icon.home' }];
export const sections = [
  { title: 'Home', tab: 'home', pages: [{ route: 'home', path: '/', source: 'site/pages/home.md', landing: true, description: 'Exact documentation home page for building apps across every host.' }] },
  { title: 'Get started', tab: 'home', pages: [
    { route: 'startHere', path: '/docs/start', source: 'start-here.md', description: 'Build an app with Exact 3 and read the latest guide.' },
    { route: 'guide', path: '/docs/guide', source: 'guide.md', description: 'Latest guide covering Exact 3 architecture and patterns.' },
    { route: 'exact2Guide', path: '/docs/exact2-guide', source: 'exact2-guide.md', description: 'Latest notes on what changed for apps built on Exact 2.' },
  ] },
];
`);
    write('../exact2-guide.md', '# Moving from Exact 2\n\nWhat to change in an older app.\n');
    const renamed = Bun.spawnSync([process.execPath, 'tools/gen.ts'], { cwd: dir });
    expect(renamed.stderr.toString()).toBe('');
    expect(renamed.exitCode).toBe(0);
    const renamedPages = JSON.parse(readFileSync(join(dir, 'content/pages.json'), 'utf8')) as { version: string; path: string; route: string }[];
    expect(renamedPages.map(p => [p.version, p.path, p.route])).toContainEqual(['latest', '/docs/exact2-guide', 'exact2Guide']);
    expect(renamedPages.map(p => [p.version, p.path, p.route])).toContainEqual(['exact2', '/docs/exact2/guide', 'exact2Guide_2']);
    expect(readFileSync(join(dir, 'content/exact2Guide.ts'), 'utf8')).toContain('"path":"/docs/exact2-guide"');
    expect(readFileSync(join(dir, 'content/exact2Guide_2.ts'), 'utf8')).toContain('"path":"/docs/exact2/guide"');
    expect(readFileSync(join(dir, 'app.contract'), 'utf8')).toContain('  exact2Guide_2 "/docs/exact2/guide" render=build');
    expect(readFileSync(join(dir, 'content/nav.ts'), 'utf8')).toContain('"route":"exact2Guide_2","depth":0,"parent":""');

    write('../versions/exact2/only-in-exact2.md', '# Only in Exact 2\n\nArchived page without a Latest counterpart.\n');
    write('../versions/exact2/navigation.ts', `
export const tabs = [{ id: 'home', title: 'Home', icon: 'symbol:icon.home' }];
export const headTitles = { '/docs/guide': 'Exact 2 Guide' };
export const sections = [
  { title: 'Get started', tab: 'home', pages: [
    { route: 'startHere', path: '/docs/start', source: 'start-here.md', description: 'Build an app with Exact 2 and read the archived guide.' },
    { route: 'guide', path: '/docs/guide', source: 'guide.md', description: 'Archived guide covering Exact 2 architecture and patterns.' },
    { route: 'onlyInExact2', path: '/docs/only-in-exact2', source: 'only-in-exact2.md', description: 'Archived page without a Latest route or redirect entry.' },
  ] },
];
`);
    const missingRedirect = Bun.spawnSync([process.execPath, 'tools/gen.ts'], { cwd: dir });
    expect(missingRedirect.exitCode).toBe(1);
    expect(missingRedirect.stderr.toString()).toContain('archived page /docs/exact2/only-in-exact2: no page lives at its Latest path /docs/only-in-exact2, and constants/redirects.ts has no redirect for it.');
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('tools/gen.ts fails loudly on root package.json version mismatch and snapshotVersion --from-git --next recovers after cutover', async () => {
  const root = mkdtempSync(join(SITE, 'node_modules/.version-cutover-'));
  const dir = join(root, 'docs/site');
  const write = (rel: string, content: string) => {
    const file = join(root, rel);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, content);
  };
  const git = (...args: string[]) => execFileSync('git', args, { cwd: root, encoding: 'utf8' }).trim();
  try {
    for (const file of [
      '../constants/site.ts', '../markdown-fences.ts', '../tools/markdown-headings.ts', '../tools/markdown-check.ts',
      '../tools/gen.ts', '../tools/descriptions.ts', '../tools/headings.ts', '../tools/page-lists.ts', '../tools/prompts.ts',
      '../tools/public-hygiene.ts', '../tools/snapshot-version.ts', '../tools/render-blocks.ts',
      '../constants/exact-contract.tmLanguage.json',
    ]) {
      const dest = resolve(dir, 'tests', file);
      mkdirSync(dirname(dest), { recursive: true });
      copyFileSync(resolve(import.meta.dir, file), dest);
    }
    copyFileSync(join(SITE, 'package.json'), join(dir, 'package.json'));
    write('package.json', JSON.stringify({ name: 'exact2', private: true }, null, 2));
    write('docs/site/constants/redirects.ts', 'export const redirects = {};\nexport const nonPageRules = [];\n');
    write('docs/site/constants/versions.ts', updateVersionsRegistrySource(readFileSync(join(SITE, 'constants/versions.ts'), 'utf8'), [], 'exact2'));
    write('docs/site/constants/navigation.ts', `
export const agentRows = [];
export const searchSuggestions = [];
export const headTitles = {};
export const tabs = [{ id: 'home', title: 'Home', icon: 'symbol:icon.home' }];
export const sections = [
  { title: 'Home', tab: 'home', pages: [{ route: 'home', path: '/', source: 'site/pages/home.md', landing: true, description: 'Exact documentation home page for building apps across every host.' }] },
  { title: 'Get started', tab: 'home', pages: [
    { route: 'startHere', path: '/docs/start', source: 'start-here.md', description: 'Build an app with Exact 2 and read the archived start guide.' },
  ] },
];
`);
    write('docs/site/pages/home.md', '# Exact Docs\n\nHome landing page for Exact.\n');
    write('contract/README.md', '# Contract\n');
    write('docs/start-here.md', '# Start here\n\nExact 2 initial draft.\n');
    write('docs/recipes/website.md', '# Recipe: a website\n\nExact 2 website recipe.\n');
    write('docs/site/prompts/recipes/website.md', '```prompt Exact 2 Website\nUse Exact 2 docs/recipes/website.md.\n```\n');
    write('docs/site/app.contract', 'routes nav\n  // routes: generated by tools/gen.ts from constants/navigation.ts\n  // routes: end\n');

    git('init', '-q');
    git('config', 'user.name', 'Test');
    git('config', 'user.email', 'test@example.com');
    git('add', '-A');
    git('commit', '-q', '-m', 'exact2 initial');

    write('docs/start-here.md', '# Start here\n\nExact 2 final docs right before cutover. Read [the CLI](../contract/README.md).\n');
    git('add', '-A');
    git('commit', '-q', '-m', 'exact2 final docs');
    const lastExact2Sha = git('rev-parse', 'HEAD');

    write('package.json', JSON.stringify({ name: 'exact3', private: true }, null, 2));
    write('docs/start-here.md', '# Start here\n\nExact 3 brand new docs. Read [the CLI](../contract/README.md).\n');
    write('docs/recipes/website.md', '# Recipe: a website\n\nExact 3 website recipe.\n');
    write('docs/site/prompts/recipes/website.md', '```prompt Exact 3 Website\nUse Exact 3 docs/recipes/website.md.\n```\n');
    write('docs/site/constants/navigation.ts', `
export const agentRows = [];
export const searchSuggestions = [];
export const headTitles = {};
export const tabs = [{ id: 'home', title: 'Home', icon: 'symbol:icon.home' }];
export const sections = [
  { title: 'Home', tab: 'home', pages: [{ route: 'home', path: '/', source: 'site/pages/home.md', landing: true, description: 'Exact documentation home page for building apps across every host.' }] },
  { title: 'Get started', tab: 'home', pages: [
    { route: 'startHere', path: '/docs/start', source: 'start-here.md', description: 'Build an app with Exact 3 and read the latest start guide.' },
  ] },
];
`);
    git('add', '-A');
    git('commit', '-q', '-m', 'cut over to exact3');

    const blocked = Bun.spawnSync([process.execPath, 'tools/gen.ts'], { cwd: dir });
    expect(blocked.exitCode).toBe(1);
    expect(blocked.stderr.toString()).toContain('docs/site/CUTOVER.md');
    const snapshot = 'run --cwd docs/site snapshot-version exact2 --from-git --next exact3';
    expect(blocked.stderr.toString()).toContain(`bun ${snapshot}`);

    expect(findLastCommitForVersion(root, 'exact2')).toBe(lastExact2Sha);

    const archivedOnly = await snapshotVersion({ id: 'exact2', fromGit: true, repoDir: root, docsDir: join(root, 'docs'), siteDir: dir });
    expect([archivedOnly.ref, archivedOnly.commit, archivedOnly.nextVersion]).toEqual([lastExact2Sha, lastExact2Sha, undefined]);
    const stillBlocked = Bun.spawnSync([process.execPath, 'tools/gen.ts'], { cwd: dir });
    expect(stillBlocked.exitCode).toBe(1);
    expect(stillBlocked.stderr.toString()).toContain('docs/site/CUTOVER.md');
    expect(stillBlocked.stderr.toString()).toContain('"exact2" is archived. Once Latest covers "exact3", set CURRENT_DOCS_VERSION = "exact3" in docs/site/constants/versions.ts.');

    const snapped = Bun.spawnSync([process.execPath, ...snapshot.split(' '), '--force'], { cwd: root });
    expect(snapped.exitCode).toBe(0);
    expect(snapped.stdout.toString()).toContain('docs/site/CUTOVER.md');
    expect(readFileSync(join(root, 'docs/versions/exact2/start-here.md'), 'utf8')).toContain('Exact 2 final docs right before cutover.');
    expect(readFileSync(join(root, 'docs/versions/exact2/recipes/website.md'), 'utf8')).toContain('Exact 2 website recipe.');
    expect(readFileSync(join(root, 'docs/versions/exact2/prompts/recipes/website.md'), 'utf8')).toContain('Use Exact 2');
    const updatedVersions = readFileSync(join(dir, 'constants/versions.ts'), 'utf8');
    expect(updatedVersions).toContain('CURRENT_DOCS_VERSION = "exact3"');
    expect(updatedVersions).toContain(`{ id: "exact2", label: "Exact 2", archived: true, commit: "${lastExact2Sha}" }`);

    const unblocked = Bun.spawnSync([process.execPath, 'tools/gen.ts'], { cwd: dir });
    expect(unblocked.stderr.toString()).toBe('');
    expect(unblocked.exitCode).toBe(0);
    expect(readFileSync(join(dir, 'content/startHere.ts'), 'utf8')).toContain('Exact 3 brand new docs.');
    const exact2Start = readFileSync(join(dir, 'content/exact2StartHere.ts'), 'utf8');
    expect(exact2Start).toContain('Exact 2 final docs right before cutover.');
    expect(exact2Start).toContain(`"href":"${BLOB}/${lastExact2Sha}/contract/README.md"`);
    expect(readFileSync(join(dir, 'content/startHere.ts'), 'utf8')).toContain(`"href":"${BLOB}/${git('rev-parse', 'HEAD')}/contract/README.md"`);

    write('package.json', JSON.stringify({ name: 'exact4', private: true }, null, 2));
    const skipped = Bun.spawnSync([process.execPath, 'tools/gen.ts'], { cwd: dir });
    expect(skipped.exitCode).toBe(1);
    expect(skipped.stderr.toString()).toContain('bun run --cwd docs/site snapshot-version exact3 --from-git --next exact4');
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('snapshotVersion copies Exact 3 @main/ guides, site/pages/ docs, and local images while excluding agents, landing, and hidden entries', async () => {
  const root = mkdtempSync(join(tmpdir(), 'exact3-version-snapshot-'));
  const write = (rel: string, content: string) => {
    const file = join(root, rel);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, content);
  };
  try {
    const docsDir = join(root, 'docs');
    const siteDir = join(docsDir, 'site');
    const svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"></svg>\n';

    write('docs/site/constants/versions.ts', readFileSync(join(SITE, 'constants/versions.ts'), 'utf8'));
    write('docs/site/pages/home.md', '# Exact Docs\n');
    write('docs/site/pages/start.md', '# Run your first Exact app\n\n![Start](hero.svg)\n\nRead [Contract](contract.md) and [Web](../../@main/web/AUTHORING.md).\n');
    write('docs/site/pages/hero.svg', svg);
    write('docs/site/pages/contract.md', '# Contract\n');
    write('docs/site/pages/agents.md', '# Agent resources\n');
    write('docs/site/fixtures/components.md', '# Components\n');
    write('web/AUTHORING.md', [
      '# Web authoring',
      '',
      '![Diagram](diagram.svg "Flow")',
      '![Remote](https://example.com/remote.png)',
      '![Escape](../../outside.svg)',
      'Inline `![Inline](inline-ignored.svg)` code.',
      '',
      '    ![Indented](indented.svg)',
      '',
      '```md',
      '![Fenced](fenced-ignored.svg)',
      '```',
      '',
    ].join('\n'));
    write('web/diagram.svg', svg);
    write('web/inline-ignored.svg', svg);
    write('web/fenced-ignored.svg', svg);
    write('cli/REFERENCE.md', '# CLI reference\n\n<a id="build-id"></a>\n## build\n');

    expect(localMarkdownImages(readFileSync(join(root, 'web/AUTHORING.md'), 'utf8'))).toEqual([
      'diagram.svg',
      '../../outside.svg',
    ]);

    const git = (...args: string[]) => execFileSync('git', args, { cwd: root, encoding: 'utf8' }).trim();
    git('init', '-q');
    git('config', 'user.name', 'Test');
    git('config', 'user.email', 'test@example.com');
    git('add', '-A');
    git('commit', '-q', '-m', 'exact3 working tree');
    const head = git('rev-parse', 'HEAD');

    const sampleSections = [
      { title: 'Home', tab: 'home' as const, pages: [{ route: 'docs', path: '/docs', source: 'site/pages/home.md', landing: true }] },
      {
        title: 'Get started',
        tab: 'home' as const,
        pages: [
          { route: 'startHere', path: '/docs/start', source: 'site/pages/start.md' },
          { route: 'startHereSite', path: '/docs/start-site', source: '@main/web/AUTHORING.md' },
        ],
      },
      { title: 'Learn', tab: 'learn' as const, pages: [{ route: 'contractForHumans', path: '/docs/learn/contract-for-humans', source: 'site/pages/contract.md' }] },
      { title: 'Reference', tab: 'reference' as const, pages: [{ route: 'commands', path: '/docs/reference/cli', source: '@main/cli/REFERENCE.md' }] },
      { title: 'Site', tab: 'home' as const, pages: [{ route: 'components', path: '/dev-components', source: 'site/fixtures/components.md', hidden: true }] },
      { title: 'For AI agents', tab: 'home' as const, pages: [{ route: 'agents', path: '/docs/agents', source: 'site/pages/agents.md' }] },
    ];
    const sampleHeadTitles = { '/docs': 'Documentation', '/docs/reference/cli': 'Exact command reference' };
    const sampleTabs = [
      { id: 'home' as const, title: 'Home', icon: 'symbol:icon.home' },
      { id: 'learn' as const, title: 'Learn', icon: 'symbol:icon.book' },
      { id: 'reference' as const, title: 'Reference', icon: 'symbol:icon.file' },
    ];

    const stripped = stripArchivedNavigation(sampleSections, sampleHeadTitles, sampleTabs);
    expect(stripped.sections.map(s => s.title)).toEqual(['Get started', 'Learn', 'Reference']);
    expect(stripped.sections.flatMap(s => s.pages.map(p => p.source))).toEqual([
      'site/pages/start.md',
      '@main/web/AUTHORING.md',
      'site/pages/contract.md',
      '@main/cli/REFERENCE.md',
    ]);
    expect(stripped.headTitles).toEqual({ '/docs/reference/cli': 'Exact command reference' });
    expect(stripped.tabs.map(t => t.id)).toEqual(['home', 'learn', 'reference']);

    const result = await snapshotVersion({
      id: 'exact3',
      label: 'Exact 3',
      repoDir: root,
      docsDir,
      siteDir,
      sections: sampleSections,
      headTitles: sampleHeadTitles,
      tabs: sampleTabs,
      existingVersions: [EXACT2],
    });

    expect(result.commit).toBe(head);
    expect(result.copiedTopLevel).toEqual([]);
    expect(result.copiedRecipes).toEqual([]);
    expect(result.copiedPrompts).toBe(false);
    expect(result.copiedRepoDocs).toEqual(['cli/REFERENCE.md', 'web/AUTHORING.md']);
    expect(result.copiedSitePages).toEqual(['pages/contract.md', 'pages/start.md']);

    expect(existsSync(join(docsDir, 'versions/exact3/@main/web/AUTHORING.md'))).toBe(true);
    expect(existsSync(join(docsDir, 'versions/exact3/@main/web/diagram.svg'))).toBe(true);
    expect(existsSync(join(docsDir, 'versions/exact3/@main/web/inline-ignored.svg'))).toBe(false);
    expect(existsSync(join(docsDir, 'versions/exact3/@main/web/fenced-ignored.svg'))).toBe(false);
    expect(existsSync(join(docsDir, 'versions/exact3/@main/cli/REFERENCE.md'))).toBe(true);
    expect(existsSync(join(docsDir, 'versions/exact3/site/pages/start.md'))).toBe(true);
    expect(existsSync(join(docsDir, 'versions/exact3/site/pages/hero.svg'))).toBe(true);
    expect(existsSync(join(docsDir, 'versions/exact3/site/pages/contract.md'))).toBe(true);
    expect(existsSync(join(docsDir, 'versions/exact3/site/pages/home.md'))).toBe(false);
    expect(existsSync(join(docsDir, 'versions/exact3/site/pages/agents.md'))).toBe(false);
    expect(existsSync(join(docsDir, 'versions/exact3/site/fixtures/components.md'))).toBe(false);

    const frozenNav = readFileSync(join(docsDir, 'versions/exact3/navigation.ts'), 'utf8');
    expect(frozenNav).toContain('"source": "site/pages/start.md"');
    expect(frozenNav).toContain('"source": "site/pages/contract.md"');
    expect(frozenNav).toContain('"source": "@main/web/AUTHORING.md"');
    expect(frozenNav).toContain('"source": "@main/cli/REFERENCE.md"');
    expect(frozenNav).not.toContain('site/pages/home.md');
    expect(frozenNav).not.toContain('site/pages/agents.md');
    expect(frozenNav).not.toContain('site/fixtures/components.md');

    rmSync(join(root, 'web/diagram.svg'));
    await expect(snapshotVersion({
      id: 'exact3',
      force: true,
      repoDir: root,
      sections: sampleSections,
      headTitles: sampleHeadTitles,
      tabs: sampleTabs,
      docsDir,
      siteDir,
    })).rejects.toThrow('web/diagram.svg');
    expect(readFileSync(join(result.targetDir, '@main/web/diagram.svg'), 'utf8')).toBe(svg);

    await expect(snapshotVersion({
      id: 'exact3-missing',
      repoDir: root,
      docsDir,
      siteDir,
      sections: [
        { title: 'Get started', tab: 'home' as const, pages: [{ route: 'missing', path: '/docs/missing', source: '@main/does/not-exist.md' }] },
      ],
      headTitles: {},
      tabs: sampleTabs,
      existingVersions: [EXACT2],
    })).rejects.toThrow('Missing referenced source "@main/does/not-exist.md"');
    expect(existsSync(join(docsDir, 'versions/exact3-missing'))).toBe(false);

    await expect(snapshotVersion({
      id: 'exact3-missing-site',
      repoDir: root,
      docsDir,
      siteDir,
      sections: [
        { title: 'Get started', tab: 'home' as const, pages: [{ route: 'missing', path: '/docs/missing', source: 'site/pages/missing.md' }] },
      ],
      headTitles: {},
      tabs: sampleTabs,
      existingVersions: [EXACT2],
    })).rejects.toThrow('Missing referenced source "site/pages/missing.md"');
    expect(existsSync(join(docsDir, 'versions/exact3-missing-site'))).toBe(false);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('Exact 3 to Exact 4 cutover with --from-git --next archives @main/ and site/pages/ docs and builds cleanly in tools/gen.ts', async () => {
  const root = mkdtempSync(join(SITE, 'node_modules/.version-exact3-cutover-'));
  const dir = join(root, 'docs/site');
  const write = (rel: string, content: string) => {
    const file = join(root, rel);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, content);
  };
  const git = (...args: string[]) => execFileSync('git', args, { cwd: root, encoding: 'utf8' }).trim();
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 40"></svg>\n';
  try {
    for (const file of [
      '../constants/site.ts', '../markdown-fences.ts', '../tools/markdown-headings.ts', '../tools/markdown-check.ts',
      '../tools/gen.ts', '../tools/descriptions.ts', '../tools/headings.ts', '../tools/page-lists.ts', '../tools/prompts.ts',
      '../tools/public-hygiene.ts', '../tools/snapshot-version.ts', '../tools/render-blocks.ts',
      '../constants/exact-contract.tmLanguage.json',
    ]) {
      const dest = resolve(dir, 'tests', file);
      mkdirSync(dirname(dest), { recursive: true });
      copyFileSync(resolve(import.meta.dir, file), dest);
    }

    write('package.json', JSON.stringify({ name: 'exact3', private: true }, null, 2));
    write('docs/site/constants/redirects.ts', 'export const redirects = {};\nexport const nonPageRules = [];\n');
    write('docs/site/constants/versions.ts', updateVersionsRegistrySource(readFileSync(join(SITE, 'constants/versions.ts'), 'utf8'), [], 'exact3'));
    write('docs/site/constants/navigation.ts', `
export const agentRows = [];
export const searchSuggestions = [];
export const headTitles = { '/docs/reference/cli': 'Exact 3 CLI reference' };
export const tabs = [
  { id: 'home', title: 'Home', icon: 'symbol:icon.home' },
  { id: 'learn', title: 'Learn', icon: 'symbol:icon.book' },
  { id: 'reference', title: 'Reference', icon: 'symbol:icon.file' },
];
export const sections = [
  { title: 'Home', tab: 'home', pages: [{ route: 'docs', path: '/docs', source: 'site/pages/home.md', landing: true, description: 'Exact 3 documentation home page for building apps.' }] },
  { title: 'Get started', tab: 'home', pages: [
    { route: 'startHere', path: '/docs/start', source: 'site/pages/start.md', description: 'Run your first Exact 3 app from a fresh checkout.' },
    { route: 'startHereSite', path: '/docs/start-site', source: '@main/web/AUTHORING.md', description: 'Author pages and routes for an Exact 3 website.' },
  ] },
  { title: 'Learn', tab: 'learn', pages: [
    { route: 'contractForHumans', path: '/docs/learn/contract-for-humans', source: 'site/pages/contract.md', description: 'Learn Exact 3 Contract components with a counter example.' },
    { route: 'webData', path: '/docs/learn/data', source: '@main/web/DATA.md', description: 'Load files and resources in an Exact 3 web page.' },
  ] },
  { title: 'Reference', tab: 'reference', pages: [
    { route: 'commands', path: '/docs/reference/cli', source: '@main/cli/REFERENCE.md', description: 'Look up Exact 3 CLI commands and exit codes.' },
  ] },
  { title: 'For AI agents', tab: 'home', pages: [
    { route: 'agents', path: '/docs/agents', source: 'site/pages/agents.md', description: 'Give your coding agent the Exact guides and reference.' },
  ] },
];
`);
    write('docs/site/pages/home.md', '# Exact 3 Docs\n\nHome landing page for Exact 3.\n');
    write('docs/site/pages/start.md', [
      '# Run your first Exact app',
      'Exact 3 frozen start guide.',
      '![Hero](hero.svg)',
      '![Diagram](../../../web/flow.svg?size=1#overview)',
      'Read [the package](https://github.com/expo/exact/blob/main/package.json) and [the example](https://github.com/expo/exact/tree/main/apps/hello).',
      'Next: [learn Contract](contract.md) or [author a site](../../@main/web/AUTHORING.md).',
    ].join('\n\n'));
    write('docs/site/pages/hero.svg', svg);
    write('docs/site/pages/contract.md', '# Your first Contract component\n\nExact 3 frozen contract guide.\n');
    write('docs/site/pages/agents.md', '# Agent resources\n\nExact 3 agent setup.\n');
    write('web/AUTHORING.md', '# Author a website\n\nExact 3 frozen web authoring guide.\n\n![Flow](flow.svg)\n\nRead [web data](DATA.md) and inspect [the implementation](src/lib.rs#L10) or [legacy](src/legacy.rs#L1).\n');
    write('web/src/lib.rs', 'pub fn f() {}\n'.repeat(10));
    write('web/src/legacy.rs', 'pub fn old() {}\n');
    write('web/flow.svg', svg);
    write('web/DATA.md', '# Data on the web\n\nExact 3 frozen data guide.\n');
    write('cli/REFERENCE.md', '# CLI reference\n\nExact 3 frozen CLI reference.\n\n<a id="build-id"></a>\n## build\n\nBuild an Exact 3 app.\n');
    write('docs/site/app.contract', 'routes nav\n  // routes: generated by tools/gen.ts from constants/navigation.ts\n  // routes: end\n');

    git('init', '-q');
    git('config', 'user.name', 'Test');
    git('config', 'user.email', 'test@example.com');
    git('add', '-A');
    git('commit', '-q', '-m', 'exact3 final docs');
    const lastExact3Sha = git('rev-parse', 'HEAD');

    write('package.json', JSON.stringify({ name: 'exact4', private: true }, null, 2));
    write('docs/site/constants/redirects.ts', `
export const redirects = {
  '/docs/learn/contract-for-humans': '/docs/exact3/learn/contract-for-humans',
  '/docs/learn/data': '/docs/exact3/learn/data',
  '/docs/reference/cli': '/docs/exact3/reference/cli',
};
export const nonPageRules = [];
`);
    write('docs/site/pages/start.md', '# Run your first Exact app\n\nExact 4 brand new start guide. Continue with [web authoring](../../@main/web/AUTHORING.md).\n');
    write('web/AUTHORING.md', '# Author a website\n\nExact 4 brand new web authoring guide.\n\n![Exact 4 flow](exact4-flow.svg)\n\nInspect [the implementation](src/lib.rs#L10).\n');
    write('web/exact4-flow.svg', svg);
    rmSync(join(root, 'web/DATA.md'));
    rmSync(join(root, 'web/src/legacy.rs'));
    rmSync(join(root, 'cli/REFERENCE.md'));
    rmSync(join(root, 'web/flow.svg'));
    rmSync(join(root, 'docs/site/pages/hero.svg'));
    write('docs/site/constants/navigation.ts', `
export const agentRows = [];
export const searchSuggestions = [];
export const headTitles = {};
export const tabs = [{ id: 'home', title: 'Home', icon: 'symbol:icon.home' }];
export const sections = [
  { title: 'Home', tab: 'home', pages: [{ route: 'docs', path: '/docs', source: 'site/pages/home.md', landing: true, description: 'Exact 4 documentation home page for building apps.' }] },
  { title: 'Get started', tab: 'home', pages: [
    { route: 'startHere', path: '/docs/start', source: 'site/pages/start.md', description: 'Run your first Exact 4 app from a fresh checkout.' },
    { route: 'startHereSite', path: '/docs/start-site', source: '@main/web/AUTHORING.md', description: 'Author pages and routes for an Exact 4 website.' },
  ] },
  { title: 'For AI agents', tab: 'home', pages: [
    { route: 'agents', path: '/docs/agents', source: 'site/pages/agents.md', description: 'Give your coding agent the Exact 4 guides and reference.' },
  ] },
];
`);
    git('add', '-A');
    git('commit', '-q', '-m', 'cut over to exact4');
    const exact4Head = git('rev-parse', 'HEAD');

    const blocked = Bun.spawnSync([process.execPath, 'tools/gen.ts'], { cwd: dir });
    expect(blocked.exitCode).toBe(1);
    expect(blocked.stderr.toString()).toContain('bun run --cwd docs/site snapshot-version exact3 --from-git --next exact4');

    const snapped = await snapshotVersion({
      id: 'exact3',
      fromGit: true,
      nextVersion: 'exact4',
      repoDir: root,
      docsDir: join(root, 'docs'),
      siteDir: dir,
    });
    expect(snapped.ref).toBe(lastExact3Sha);
    expect(snapped.commit).toBe(lastExact3Sha);
    expect(snapped.copiedRepoDocs).toEqual(['cli/REFERENCE.md', 'web/AUTHORING.md', 'web/DATA.md']);
    expect(snapped.copiedSitePages).toEqual(['pages/contract.md', 'pages/start.md']);
    expect(existsSync(join(root, 'docs/versions/exact3/@main/web/flow.svg'))).toBe(true);
    expect(existsSync(join(root, 'docs/versions/exact3/site/pages/hero.svg'))).toBe(true);

    const unblocked = Bun.spawnSync([process.execPath, 'tools/gen.ts'], { cwd: dir });
    expect(unblocked.stderr.toString()).toBe('');
    expect(unblocked.exitCode).toBe(0);

    const generatedPages = JSON.parse(readFileSync(join(dir, 'content/pages.json'), 'utf8')) as { version: string; path: string; route: string }[];
    const exact3Paths = generatedPages.filter(p => p.version === 'exact3').map(p => p.path);
    expect(exact3Paths).toEqual([
      '/docs/exact3/start',
      '/docs/exact3/start-site',
      '/docs/exact3/learn/contract-for-humans',
      '/docs/exact3/learn/data',
      '/docs/exact3/reference/cli',
    ]);
    expect(exact3Paths).not.toContain('/docs/exact3/agents');

    const latestStart = readFileSync(join(dir, 'content/startHere.ts'), 'utf8');
    const latestAuthoring = readFileSync(join(dir, 'content/startHereSite.ts'), 'utf8');
    const exact3Start = readFileSync(join(dir, 'content/exact3StartHere.ts'), 'utf8');
    const exact3Authoring = readFileSync(join(dir, 'content/exact3StartHereSite.ts'), 'utf8');
    const exact3Data = readFileSync(join(dir, 'content/exact3WebData.ts'), 'utf8');
    const exact3Cli = readFileSync(join(dir, 'content/exact3Commands.ts'), 'utf8');
    const exact3CliMd = readFileSync(join(dir, 'assets/markdown/exact3Commands.md'), 'utf8');
    const exact3AuthoringMd = readFileSync(join(dir, 'assets/markdown/exact3StartHereSite.md'), 'utf8');

    expect(latestStart).toContain('Exact 4 brand new start guide.');
    expect(latestAuthoring).toContain('Exact 4 brand new web authoring guide.');
    expect(latestAuthoring).toContain(`"href":"${BLOB}/${exact4Head}/web/src/lib.rs#L10"`);
    expect(latestAuthoring).toContain('"href":"/assets/images/web/exact4-flow.svg"');
    expect(readFileSync(join(dir, 'assets/markdown/startHereSite.md'), 'utf8')).toContain('https://exact.expo.dev/assets/images/web/exact4-flow.svg');

    expect(exact3Start).toContain('Exact 3 frozen start guide.');
    expect(exact3Start).not.toContain('Exact 4 brand new start guide.');
    expect(exact3Start).toContain('"href":"/docs/exact3/learn/contract-for-humans"');
    expect(exact3Start).toContain('"href":"/docs/exact3/start-site"');
    expect(exact3Start).toContain('"href":"/assets/images/docs/versions/exact3/site/pages/hero.svg"');
    expect(exact3Start).toContain('"href":"/assets/images/docs/versions/exact3/@main/web/flow.svg?size=1#overview"');
    expect(exact3Start).toContain(`"href":"${BLOB}/${lastExact3Sha}/package.json"`);
    expect(exact3Start).toContain(`"href":"https://github.com/expo/exact/tree/${lastExact3Sha}/apps/hello"`);
    const exact3StartMd = readFileSync(join(dir, 'assets/markdown/exact3StartHere.md'), 'utf8');
    expect(exact3StartMd).toContain(`${BLOB}/${lastExact3Sha}/package.json`);
    expect(exact3StartMd).toContain('https://exact.expo.dev/assets/images/docs/versions/exact3/@main/web/flow.svg?size=1#overview');
    expect(JSON.parse(readFileSync(join(dir, 'content/nav.json'), 'utf8')).latestLabel).toBe('Exact 4');

    expect(exact3Authoring).toContain('Exact 3 frozen web authoring guide.');
    expect(exact3Authoring).not.toContain('Exact 4 brand new web authoring guide.');
    expect(exact3Authoring).toContain('"href":"/docs/exact3/learn/data"');
    expect(exact3Authoring).toContain(`"href":"${BLOB}/${lastExact3Sha}/web/src/lib.rs#L10"`);
    expect(exact3Authoring).toContain(`"href":"${BLOB}/${lastExact3Sha}/web/src/legacy.rs#L1"`);
    expect(exact3Authoring).not.toContain(exact4Head);
    expect(exact3Authoring).toContain('"href":"/assets/images/docs/versions/exact3/@main/web/flow.svg"');
    expect(exact3AuthoringMd).toContain('https://exact.expo.dev/docs/exact3/learn/data.md');
    expect(exact3AuthoringMd).toContain(`${BLOB}/${lastExact3Sha}/web/src/lib.rs#L10`);
    expect(exact3AuthoringMd).toContain('https://exact.expo.dev/assets/images/docs/versions/exact3/@main/web/flow.svg');

    expect(exact3Data).toContain('Exact 3 frozen data guide.');
    expect(exact3Cli).toContain('Exact 3 frozen CLI reference.');
    expect(exact3Cli).toContain('"href":"build"');
    expect(exact3Cli).not.toContain('build-id');
    expect(exact3CliMd).not.toContain('build-id');

    rmSync(join(root, 'docs/versions/exact3/site/pages/hero.svg'));
    write('docs/site/pages/hero.svg', svg);
    const missingImage = Bun.spawnSync([process.execPath, 'tools/gen.ts'], { cwd: dir });
    expect(missingImage.exitCode).toBe(1);
    expect(missingImage.stderr.toString()).toContain('image hero.svg does not exist');

    await expect(snapshotVersion({
      id: 'exact4-missing',
      fromRef: exact4Head,
      repoDir: root,
      docsDir: join(root, 'docs'),
      siteDir: dir,
      sections: [
        { title: 'Reference', tab: 'reference' as const, pages: [{ route: 'commands', path: '/docs/reference/cli', source: '@main/cli/REFERENCE.md' }] },
      ],
      headTitles: {},
      tabs: [{ id: 'reference' as const, title: 'Reference', icon: 'symbol:icon.file' }],
    })).rejects.toThrow(`Missing referenced source "@main/cli/REFERENCE.md" (cli/REFERENCE.md) at commit ${exact4Head}.`);
    expect(existsSync(join(root, 'docs/versions/exact4-missing'))).toBe(false);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('current Exact 3 navigation snapshots cleanly with /docs/start and all @main/ and site/pages/ docs preserved', async () => {
  const repoDir = resolve(SITE, '../..');
  const stripped = stripArchivedNavigation(latestSections, latestHeadTitles, latestTabs);
  const keptPages = stripped.sections.flatMap(s => s.pages);
  expect(keptPages.some(p => p.path === '/docs/start' && p.source === 'site/pages/start.md')).toBe(true);
  expect(keptPages.some(p => p.source === 'site/pages/agents.md')).toBe(false);
  expect(keptPages.some(p => p.source === 'site/pages/home.md')).toBe(false);
  expect(keptPages.some(p => p.source === 'site/pages/root.md')).toBe(false);
  expect(keptPages.some(p => p.source.startsWith('site/fixtures/'))).toBe(false);
  expect(keptPages.filter(p => p.source.startsWith('@main/')).length).toBeGreaterThan(0);
  expect(keptPages.filter(p => p.source.startsWith('site/pages/')).length).toBeGreaterThan(0);

  const root = mkdtempSync(join(tmpdir(), 'exact3-live-nav-snapshot-'));
  try {
    const docsDir = join(root, 'docs');
    const siteDir = join(docsDir, 'site');
    mkdirSync(join(siteDir, 'constants'), { recursive: true });
    writeFileSync(join(siteDir, 'constants/versions.ts'), readFileSync(join(SITE, 'constants/versions.ts'), 'utf8'));

    const result = await snapshotVersion({
      id: 'exact3',
      fromRef: 'HEAD',
      repoDir,
      docsDir,
      siteDir,
      existingVersions: [EXACT2],
    });

    expect(result.copiedRepoDocs.length).toBeGreaterThan(0);
    expect(result.copiedSitePages).toContain('pages/start.md');
    for (const repoPath of result.copiedRepoDocs) {
      expect(existsSync(join(result.targetDir, '@main', repoPath))).toBe(true);
    }
    for (const siteRel of result.copiedSitePages) {
      expect(existsSync(join(result.targetDir, 'site', siteRel))).toBe(true);
    }
    const frozenNav = readFileSync(join(result.targetDir, 'navigation.ts'), 'utf8');
    expect(frozenNav).toContain('"/docs/start"');
    expect(frozenNav).not.toContain('site/pages/agents.md');
    expect(frozenNav).not.toContain('site/pages/home.md');
    expect(frozenNav).not.toContain('site/fixtures/components.md');
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
