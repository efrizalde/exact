import { existsSync, readFileSync, readdirSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { marked } from 'marked';
import { site } from '../constants/site.ts';
import { archivedVersions, LATEST_VERSION } from '../constants/versions.ts';
import { proseLines } from '../markdown-fences.ts';

const SITE = resolve(import.meta.dir, '..');
const DIST = resolve(SITE, process.argv[2] ?? 'dist');
const ORIGIN = site.origin;
type Page = { version?: string; path: string; title: string; description: string };
const pages: Page[] = JSON.parse(readFileSync(join(SITE, 'content/pages.json'), 'utf8'));
const versionOf = (p: Page) => p.version ?? LATEST_VERSION;
const isArchived = (p: Page) => versionOf(p) !== LATEST_VERSION;
const latestPages = pages.filter(p => !isArchived(p));

const problems: string[] = [];
const fail = (where: string, what: string) => problems.push(`${where}: ${what}`);
const markdownPath = (path: string) => `${path === '/' ? '/index' : path}.md`;

const LEAKED_HTML = /<\/?(div|span|p|a|img|br|section|details|summary|table|tr|td|pre|code|button)\b[^>]*>/i;
const LEAKED_CSS = /\b(class|className|style)="[^"]*"/;
const CODE_SPAN = /(`+)(?:(?!\n\s*\n)[\s\S])*?\1/g;
const LINK = /!?\[[^\]]*\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g;

function prose(where: string, body: string): string[] {
  const lines = body.split('\n');
  const { indices, unclosed } = proseLines(lines);
  if (unclosed !== null) fail(where, `the code fence opened on body line ${unclosed} is never closed`);
  return indices.map(i => lines[i]).join('\n').replace(CODE_SPAN, 'code').split('\n');
}

function reaches(href: string): boolean {
  if (!href.startsWith(`${ORIGIN}/`)) return true;
  const file = decodeURI(href.slice(ORIGIN.length).split('#')[0].split('?')[0]);
  return file === '/llms.txt' || existsSync(join(DIST, file.slice(1))) || (file === '/' && existsSync(join(DIST, 'index.html')));
}

for (const p of pages) {
  const where = markdownPath(p.path);
  const file = join(DIST, where.slice(1));
  if (!existsSync(file)) { fail(where, 'missing'); continue; }
  const text = readFileSync(file, 'utf8');
  const front = text.match(/^---\n([\s\S]*?)\n---\n/);
  if (!front) { fail(where, 'no frontmatter'); continue; }
  const fields = Object.fromEntries(front[1].split('\n').map(line => {
    const at = line.indexOf(': ');
    try { return [line.slice(0, at), JSON.parse(line.slice(at + 2))]; } catch { return [line, undefined]; }
  }));
  if (fields.title !== p.title) fail(where, `frontmatter title ${JSON.stringify(fields.title)} is not the page title`);
  if (typeof fields.description !== 'string' || !fields.description.trim()) fail(where, 'frontmatter description is missing or empty');
  const archived = isArchived(p);
  if (archived) {
    if (fields.version !== versionOf(p)) fail(where, `archived frontmatter version is ${JSON.stringify(fields.version)}, expected ${JSON.stringify(versionOf(p))}`);
    if (fields.archived !== true) fail(where, 'archived frontmatter is missing archived: true');
  }
  const body = text.slice(front[0].length);
  if (archived) {
    if (!body.includes(`For the latest documentation, fetch: ${ORIGIN}/llms.txt`)) fail(where, 'no archived latest llms.txt callout');
    if (!body.includes(`${ORIGIN}/docs/${versionOf(p)}/llms.txt`)) fail(where, 'no archived version llms.txt pointer');
  } else if (!body.includes(`> Fetch the complete documentation index at: ${ORIGIN}/llms.txt`)) {
    fail(where, 'no llms.txt pointer');
  }
  const lines = prose(where, body);
  const article = archived
    ? body.replace(/^\n*> ## Archived documentation\n(?:> .*\n)*/, '')
    : body.replace(/^\n*> ## Documentation index\n> Fetch the complete documentation index at: .*\n(?:> .*\n)*/, '');
  const feedbackBlock = /^(\n*# .*\n)(?<gap>\n?)<AgentInstructions>\n(?<instructions>[\s\S]*?)\n<\/AgentInstructions>\n/;
  const anyFeedbackBlock = /^<AgentInstructions>\n[\s\S]*?\n<\/AgentInstructions>$/m;
  const feedback = article.match(feedbackBlock)?.groups;
  const instructions = feedback?.gap ? feedback.instructions : undefined;
  const tokens = marked.lexer(article.replace(anyFeedbackBlock, ''), { gfm: true });
  if (!tokens.some(token => token.type === 'heading' && token.depth === 1 && token.text.trim())) fail(where, 'no H1');
  let above = 0;
  marked.walkTokens(tokens, token => {
    if (token.type !== 'heading') return;
    const heading = token.raw.split('\n', 1)[0].slice(0, 80);
    if (!token.text.trim()) {
      fail(where, `an empty heading: ${heading}`);
      return;
    }
    const level = token.depth;
    if (level > above + 1) fail(where, `a level ${level} heading below a level ${above} heading: ${heading}`);
    above = level;
  });
  const cli = archived ? 'bun exact.mjs' : 'exact';
  if (!instructions?.includes(`Exact docs: ${ORIGIN + p.path}:`) || !instructions.includes(`\`${cli} feedback status\``) ||
      !instructions.includes(`\`${cli} feedback note `) || !instructions.includes('never')) {
    fail(where, 'no policy-aware feedback block naming this page below the H1');
  }
  if (lines.filter(line => line.trim()).length < 3) fail(where, 'nothing below the pointer and the H1');
  lines.forEach(line => {
    const html = line.match(LEAKED_HTML);
    if (html) fail(where, `raw HTML in the prose: ${html[0]}`);
    if (/<!--\s*Published on exact\.expo\.dev\b/.test(line)) fail(where, 'unstripped Published on exact.expo.dev banner comment');
    const css = line.match(LEAKED_CSS);
    if (css) fail(where, `a CSS class or style in the prose: ${css[0]}`);
    if (/\S\. \.(\s|$)/.test(line)) fail(where, `a doubled period: ${line.trim().slice(0, 80)}`);
    for (const [, href] of line.matchAll(LINK)) if (!reaches(href)) fail(where, `${href} is no file in dist`);
  });
}

const expected = new Set(pages.map(p => markdownPath(p.path)));
const written = readdirSync(DIST, { recursive: true, encoding: 'utf8' })
  .filter(f => f.endsWith('.md') && !f.startsWith('assets/'))
  .map(f => `/${f.split('\\').join('/')}`);
for (const f of written) if (!expected.has(f) && f !== '/404.md' && f !== '/sitemap.md') fail(f, 'is no page in content/pages.json');
if (!written.includes('/404.md')) fail('/404.md', 'missing');

const llms = existsSync(join(DIST, 'llms.txt')) ? readFileSync(join(DIST, 'llms.txt'), 'utf8') : '';
if (!llms) fail('/llms.txt', 'missing');
else {
  for (const p of latestPages) if (!llms.includes(`](${ORIGIN}${markdownPath(p.path)})`)) fail('/llms.txt', `does not list ${markdownPath(p.path)}`);
  for (const p of pages.filter(isArchived)) if (llms.includes(`](${ORIGIN}${markdownPath(p.path)})`)) fail('/llms.txt', `lists archived page ${markdownPath(p.path)}`);
  for (const v of archivedVersions) {
    if (!llms.includes(`${ORIGIN}/docs/${v.id}/llms.txt`)) fail('/llms.txt', `missing archived version footnote for ${v.id}`);
  }
}

for (const v of archivedVersions) {
  const versionLlmsPath = join(DIST, 'docs', v.id, 'llms.txt');
  const versionLlms = existsSync(versionLlmsPath) ? readFileSync(versionLlmsPath, 'utf8') : '';
  if (!versionLlms) fail(`/docs/${v.id}/llms.txt`, 'missing');
  else {
    for (const p of pages.filter(page => versionOf(page) === v.id)) {
      if (!versionLlms.includes(`](${ORIGIN}${markdownPath(p.path)})`)) fail(`/docs/${v.id}/llms.txt`, `does not list ${markdownPath(p.path)}`);
    }
  }
}

const sitemap = existsSync(join(DIST, 'sitemap.md')) ? readFileSync(join(DIST, 'sitemap.md'), 'utf8') : '';
if (!sitemap) fail('/sitemap.md', 'missing');
else {
  for (const p of latestPages) if (!sitemap.includes(`](${ORIGIN}${markdownPath(p.path)}) | Type: `)) fail('/sitemap.md', `does not list ${markdownPath(p.path)}`);
  for (const p of pages.filter(isArchived)) if (sitemap.includes(`](${ORIGIN}${markdownPath(p.path)})`)) fail('/sitemap.md', `lists archived page ${markdownPath(p.path)}`);
}

if (problems.length) {
  console.error(`markdown-check: ${problems.length} problems\n${problems.map(p => `  ${p}`).join('\n')}`);
  process.exit(1);
}
console.log(`markdown-check: ${pages.length} .md pages, 404.md, llms.txt and sitemap.md are valid`);
