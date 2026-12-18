import { marked, type Token } from 'marked';

export const PUBLISHED_BANNER =
  '<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->';

const PUBLISHED_BANNER_PREFIX = /^<!--\s*Published on exact\.expo\.dev\b[^\r\n]*?-->[ \t]*(?:\r?\n)+/;
const PUBLISHED_BANNER_REPEATED = /^(?:<!--\s*Published on exact\.expo\.dev\b[^\r\n]*?-->[ \t]*(?:\r?\n)+)+/;

export function stripPublishedBanner(markdown: string): string {
  return markdown.replace(PUBLISHED_BANNER_REPEATED, '');
}

export function hasPublishedBanner(markdown: string): boolean {
  return PUBLISHED_BANNER_PREFIX.test(markdown);
}

export function pageMarkdown(tokens: Token[], rewrite: (raw: string) => string, sectionTitle?: string) {
  const content = sectionTitle === undefined ? tokens : tokens.slice(1);
  const body = content.map(token => token.type === 'code' ? token.raw : rewrite(token.raw)).join('');
  return sectionTitle === undefined ? body.trim() : `# ${sectionTitle}\n\n${body.replace(/^(?:[ \t]*\n)+/, '').trimEnd()}`;
}

export function markdownHeadings(markdown: string) {
  let offset = 0;
  const headings = marked.lexer(markdown, { gfm: true }).flatMap(token => {
    const start = offset;
    offset += token.raw.length;
    return token.type === 'heading' ? [{ level: token.depth, text: token.text.trim(), start, headingEnd: offset }] : [];
  });
  return headings.map((heading, i) => ({
    ...heading,
    end: headings.slice(i + 1).find(next => next.level <= heading.level)?.start ?? markdown.length,
  }));
}
