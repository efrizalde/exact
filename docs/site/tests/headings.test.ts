import { expect, test } from 'bun:test';
import { marked } from 'marked';
import { plain } from '../tools/descriptions.ts';
import { repoLinkResolves, repoLinkUrl, resolveAnchor, routeNamer, slugger, splitDocHeadings } from '../tools/headings.ts';
import { siteOverview } from '../tools/page-lists.ts';
import { updateVersionsRegistrySource } from '../tools/snapshot-version.ts';

test('split docs guide resolves authored #overview-2 to the destination page fragment (#overview)', () => {
  const md = [
    '# Guide',
    '',
    '## Overview',
    'First section.',
    '',
    '## Overview',
    'Second section.',
    '',
    '### Overview',
    'Nested overview inside second section.',
    '',
    '### Overview',
    'Second nested overview.',
  ].join('\n');
  const tokens = marked.lexer(md, { gfm: true });
  const { title, parts, anchors } = splitDocHeadings(tokens, '/docs/guide', true, plain);
  expect(title).toBe('Guide');
  expect(parts.map(p => p.anchor)).toEqual(['overview', 'overview-1']);
  // Simulate rendering destination page `/docs/guide/overview-1` (its leading H2 is skipped, reserving no ID).
  const destSlug = slugger();
  const destRenderedIds: string[] = [];
  for (const t of parts[1].tokens) {
    if (t.type !== 'heading') continue;
    if (t === parts[1].tokens[0]) continue;
    destRenderedIds.push(destSlug(plain(t.tokens)));
  }
  expect(destRenderedIds).toEqual(['overview', 'overview-1']);

  const skipped = new Set(['contents']);
  expect(resolveAnchor('/docs/guide', true, anchors, 'overview', skipped)).toEqual({ href: '/docs/guide/overview', ok: true });
  expect(resolveAnchor('/docs/guide', true, anchors, 'overview-1', skipped)).toEqual({ href: '/docs/guide/overview-1', ok: true });
  expect(resolveAnchor('/docs/guide', true, anchors, 'overview-2', skipped)).toEqual({ href: '/docs/guide/overview-1#overview', ok: true });
  expect(resolveAnchor('/docs/guide', true, anchors, 'overview-3', skipped)).toEqual({ href: '/docs/guide/overview-1#overview-1', ok: true });
});

test('slugger avoids empty/dash IDs, keeps numbered suffixes unique, skips H1, distinguishes camel-cased split routes, and runs in linear time', () => {
  const slug = slugger();
  // Emoji- and punctuation-only headings never become "" or "-".
  expect(slug('🎉')).toBe('section');
  expect(slug('---')).toBe('section-1');
  expect(slug(' - ')).toBe('section-2');
  expect(slug('🚀 Launch')).toBe('launch');

  // Unique across numbered suffixes.
  const s2 = slugger();
  expect([s2('Heading'), s2('Heading 1'), s2('Heading'), s2('Heading 2'), s2('Heading')]).toEqual([
    'heading',
    'heading-1',
    'heading-2',
    'heading-2-1',
    'heading-3',
  ]);

  // Skipped H1 reserves no ID for following headings.
  const doc = splitDocHeadings(marked.lexer('# Overview\n\n## Overview\n\n### Details\n', { gfm: true }), '/docs/one', false, plain);
  expect(doc.title).toBe('Overview');
  expect(doc.anchors.get('overview')).toEqual({ path: '/docs/one', fragment: 'overview' });

  // Split route names stay distinct after camel-casing (`heading-1` vs `heading1`).
  const nextRoute = routeNamer();
  expect(nextRoute('/docs/guide/heading-1')).toBe('docsGuideHeading1');
  expect(nextRoute('/docs/guide/heading1')).toBe('docsGuideHeading1_2');
  expect(nextRoute('/docs/guide/heading-1')).toBe('docsGuideHeading1_3');

  // Linear time over 20,000 adversarial numbered/duplicate headings.
  const fast = slugger();
  const start = performance.now();
  const seen = new Set<string>();
  for (let i = 1; i <= 10_000; i++) seen.add(fast(`Item ${i}`));
  for (let i = 1; i <= 10_000; i++) seen.add(fast('Item'));
  expect(seen.size).toBe(20_000);
  expect(performance.now() - start).toBeLessThan(2000);
});

test('get_site_overview serves the loaded build overview without fetching unversioned llms.txt (#1388)', async () => {
  const { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } = await import('node:fs');
  const { dirname, join, resolve } = await import('node:path');
  const { pathToFileURL } = await import('node:url');
  const siteDir = resolve(import.meta.dir, '..');
  const root = mkdtempSync(join(siteDir, 'node_modules/.overview-test-'));
  const dir = join(root, 'docs/site');
  const write = (path: string, content: string) => {
    const file = join(dir, path);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, content);
  };
  try {
    for (const file of [
      '../app.ts', '../constants/site.ts', '../constants/search.ts', '../markdown-fences.ts',
      '../tools/markdown-headings.ts', '../tools/gen.ts', '../tools/descriptions.ts',
      '../tools/headings.ts', '../tools/page-lists.ts', '../tools/prompts.ts',
      '../tools/public-hygiene.ts', '../tools/snapshot-version.ts', '../tools/render-blocks.ts',
      '../constants/exact-contract.tmLanguage.json',
    ]) {
      const dest = resolve(dir, 'tests', file);
      mkdirSync(dirname(dest), { recursive: true });
      copyFileSync(resolve(import.meta.dir, file), dest);
    }
    write('constants/versions.ts', updateVersionsRegistrySource(readFileSync(resolve(import.meta.dir, '../constants/versions.ts'), 'utf8'), []));
    write('constants/navigation.ts', `
export const agentRows = [];
export const searchSuggestions = [];
export const headTitles = {};
export const tabs = [{ id: 'learn', title: 'Learn', icon: '' }];
export const sections = [{ title: 'Learn', tab: 'learn', pages: [
  { route: 'guide', path: '/guide', source: 'guide.md', description: 'Guide summary for overview test.' },
] }];
`);
    write('constants/redirects.ts', 'export const redirects = {};\n');
    write('app.contract', '  // routes: generated by tools/gen.ts from constants/navigation.ts\n  // routes: end\n');
    write('../guide.md', '# Guide\n\nOpening text for the guide.\n');
    const gen = Bun.spawnSync([process.execPath, 'tools/gen.ts'], { cwd: dir });
    expect(gen.stderr.toString()).toBe('');
    expect(gen.exitCode).toBe(0);

    const pages = JSON.parse(readFileSync(join(dir, 'content/pages.json'), 'utf8'));
    const { site } = await import(pathToFileURL(join(dir, 'constants/site.ts')).href);
    const expected = siteOverview(pages, site.origin, site);
    const { answer } = await import(pathToFileURL(join(dir, 'app.ts')).href);
    const origFetch = globalThis.fetch;
    globalThis.fetch = (() => {
      throw new Error('get_site_overview must not fetch unversioned /assets/llms.txt');
    }) as typeof fetch;
    try {
      const res = await answer('answerTool', ['get_site_overview', '', '', 0], {} as never, {} as never, {} as never);
      expect(res).toEqual({ failed: false, text: expected });
    } finally {
      globalThis.fetch = origFetch;
    }
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('repoLinkResolves validates repo files, line ranges, Markdown anchors, and directories', async () => {
  const { mkdirSync, mkdtempSync, rmSync, writeFileSync } = await import('node:fs');
  const { dirname, join, resolve } = await import('node:path');
  const siteDir = resolve(import.meta.dir, '..');
  const root = mkdtempSync(join(siteDir, 'node_modules/.repo-link-test-'));
  const write = (rel: string, content: string) => {
    const file = join(root, rel);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, content);
  };
  try {
    write('src/mod.rs', 'fn one() {}\nfn two() {}\n');
    write('src/no-newline.rs', 'fn only() {}');
    write('src/empty.rs', '');
    write('guide/README.md', [
      '# Title',
      '',
      '## See [the *guide*](other.md)',
      '',
      '## Repeated',
      '',
      '## Repeated',
      '',
      '> ## In quote',
      '> ```html',
      '> <a id="in-quote-code"></a>',
      '> ```',
      '',
      '- Item',
      '',
      '  ### In list',
      '',
      '  ```html',
      '  <a id="in-list-code"></a>',
      '  ```',
      '',
      'Inline `<a id="inline-code"></a>` and <a class="x" id=\'single\'></a> and <h2 id="hdr">H</h2>.',
      '<a id="explicit"></a>',
      '<a name="legacy"></a>',
      '<!-- <a id="commented"></a> -->',
      '',
      '```html',
      '<a id="in-code"></a>',
      '```',
      '',
    ].join('\n'));
    write('apps/demo/README.md', '# Demo\n');

    const cache = new Map<string, Set<string>>();
    const ok = (path: string, anchor = '') => repoLinkResolves(root, path, anchor, plain, cache);

    expect(ok('src/mod.rs')).toBe(true);
    expect(ok('src/mod.rs', 'L1')).toBe(true);
    expect(ok('src/mod.rs', 'L2')).toBe(true);
    expect(ok('src/mod.rs', 'L1-L2')).toBe(true);
    expect(ok('src/mod.rs', 'L0')).toBe(false);
    expect(ok('src/mod.rs', 'L2-L1')).toBe(false);
    expect(ok('src/mod.rs', 'L3')).toBe(false);
    expect(ok('src/mod.rs', 'L1-2')).toBe(false);
    expect(ok('src/mod.rs', 'l1')).toBe(false);
    expect(ok('src/mod.rs', 'nonexistent')).toBe(false);
    expect(ok('src/no-newline.rs', 'L1')).toBe(true);
    expect(ok('src/no-newline.rs', 'L2')).toBe(false);
    expect(ok('src/empty.rs')).toBe(true);
    expect(ok('src/empty.rs', 'L1')).toBe(false);
    expect(ok('src/missing.rs')).toBe(false);
    expect(ok('../outside.rs')).toBe(false);

    expect(ok('guide/README.md', 'see-the-guide')).toBe(true);
    expect(ok('guide/README.md', 'repeated')).toBe(true);
    expect(ok('guide/README.md', 'repeated-1')).toBe(true);
    expect(ok('guide/README.md', 'in-quote')).toBe(true);
    expect(ok('guide/README.md', 'in-list')).toBe(true);
    expect(ok('guide/README.md', 'single')).toBe(true);
    expect(ok('guide/README.md', 'hdr')).toBe(true);
    expect(ok('guide/README.md', 'explicit')).toBe(true);
    expect(ok('guide/README.md', 'legacy')).toBe(true);
    expect(ok('guide/README.md', 'in-code')).toBe(false);
    expect(ok('guide/README.md', 'in-quote-code')).toBe(false);
    expect(ok('guide/README.md', 'in-list-code')).toBe(false);
    expect(ok('guide/README.md', 'inline-code')).toBe(false);
    expect(ok('guide/README.md', 'commented')).toBe(false);
    expect(ok('guide/README.md', 'missing-heading')).toBe(false);
    expect(ok('guide/README.md', 'L1-L3')).toBe(true);
    expect(ok('guide/README.md', 'L99')).toBe(false);

    expect(ok('apps/demo')).toBe(true);
    expect(ok('apps/demo/')).toBe(true);
    expect(ok('apps/demo/', 'nonexistent')).toBe(false);
    expect(ok('apps/demo/', 'L1')).toBe(false);
    expect(ok('')).toBe(true);
    expect(ok('', 'nonexistent')).toBe(false);

    const sha = 'a'.repeat(40);
    expect(repoLinkUrl(root, 'src/mod.rs', 'L1-L2', sha)).toBe(`https://github.com/expo/exact/blob/${sha}/src/mod.rs#L1-L2`);
    expect(repoLinkUrl(root, 'guide/README.md', 'L1-L3', sha)).toBe(`https://github.com/expo/exact/blob/${sha}/guide/README.md?plain=1#L1-L3`);
    expect(repoLinkUrl(root, 'guide/README.md', 'see-the-guide', sha)).toBe(`https://github.com/expo/exact/blob/${sha}/guide/README.md#see-the-guide`);
    expect(repoLinkUrl(root, 'apps/demo/', '', sha)).toBe(`https://github.com/expo/exact/tree/${sha}/apps/demo`);
    expect(repoLinkUrl(root, '', '', sha)).toBe(`https://github.com/expo/exact/tree/${sha}`);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test('tools/gen.ts catches broken site-page links, escaped @main paths, malformed source anchors, and directory anchors', async () => {
  const { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } = await import('node:fs');
  const { dirname, join, resolve } = await import('node:path');
  const siteDir = resolve(import.meta.dir, '..');
  const root = mkdtempSync(join(siteDir, 'node_modules/.gen-links-test-'));
  const dir = join(root, 'docs/site');
  const write = (rel: string, content: string) => {
    const file = join(root, rel);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, content);
  };
  try {
    for (const file of [
      '../constants/site.ts', '../constants/search.ts', '../markdown-fences.ts',
      '../tools/markdown-headings.ts', '../tools/gen.ts', '../tools/descriptions.ts',
      '../tools/headings.ts', '../tools/page-lists.ts', '../tools/prompts.ts',
      '../tools/public-hygiene.ts', '../tools/snapshot-version.ts', '../tools/render-blocks.ts',
      '../constants/exact-contract.tmLanguage.json',
    ]) {
      const dest = resolve(dir, 'tests', file);
      mkdirSync(dirname(dest), { recursive: true });
      copyFileSync(resolve(import.meta.dir, file), dest);
    }
    write('docs/site/constants/versions.ts', updateVersionsRegistrySource(readFileSync(resolve(import.meta.dir, '../constants/versions.ts'), 'utf8'), []));
    write('docs/site/constants/navigation.ts', `
export const agentRows = [];
export const searchSuggestions = [];
export const headTitles = {};
export const tabs = [{ id: 'learn', title: 'Learn', icon: '' }];
export const sections = [{ title: 'Learn', tab: 'learn', pages: [
  { route: 'start', path: '/docs/start', source: 'site/pages/start.md', description: 'Start page description for link validation test.' },
  { route: 'guide', path: '/docs/guide', source: '@main/web/GUIDE.md', description: 'Guide page description for link validation test.' },
] }];
`);
    write('docs/site/constants/redirects.ts', 'export const redirects = {};\n');
    write('docs/site/app.contract', '  // routes: generated by tools/gen.ts from constants/navigation.ts\n  // routes: end\n');
    write('web/src/mod.rs', 'fn a() {}\nfn b() {}\n');
    write('apps/demo/README.md', '# Demo\n\n## See [the *guide*](other.md)\n');
    write('docs/missing.md', '# Exists under docs but not above repo root\n');
    write('docs/site/pages/start.md', '# Start\n\nOpen [the repo](../../@main/) or [the guide](../../@main/web/GUIDE.md).\n\n## Setup\n\nSteps.\n');
    write('web/GUIDE.md', '# Guide\n\nSee [code](src/mod.rs#L1-L2), [demo](../apps/demo/), [section](../apps/demo/README.md#see-the-guide), and [start](../docs/site/pages/start.md#setup).\n');

    const okRun = Bun.spawnSync([process.execPath, 'tools/gen.ts'], { cwd: dir });
    expect(okRun.stderr.toString()).toBe('');
    expect(okRun.exitCode).toBe(0);
    const guideData = readFileSync(join(dir, 'content/guide.ts'), 'utf8');
    expect(guideData).toContain('/tree/');
    expect(guideData).toContain('/apps/demo"');
    const markdown = readFileSync(join(dir, 'assets/markdown/guide.md'), 'utf8');
    expect(markdown).toContain('/docs/start.md#setup)');
    expect(guideData).toContain('"/docs/start#setup"');
    const startData = readFileSync(join(dir, 'content/start.ts'), 'utf8');
    expect(startData).toContain('/tree/');

    write('docs/site/pages/start.md', '# Start\n\nOpen [typo](does-not-exist.md).\n');
    write('web/GUIDE.md', '# Guide\n\nSee [bad range](src/mod.rs#L1-2), [dir anchor](../apps/demo/#nope), and [escaped](../../missing.md).\n');
    const badRun = Bun.spawnSync([process.execPath, 'tools/gen.ts'], { cwd: dir });
    expect(badRun.exitCode).toBe(1);
    const stderr = badRun.stderr.toString();
    expect(stderr).toContain('site/pages/start.md -> site/pages/does-not-exist.md#');
    expect(stderr).toContain('@main/web/GUIDE.md -> @main/web/src/mod.rs#L1-2');
    expect(stderr).toContain('@main/web/GUIDE.md -> @main/apps/demo/#nope');
    expect(stderr).toContain('@main/web/GUIDE.md -> missing.md#');
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
