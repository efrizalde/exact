import type { Token, Tokens } from 'marked';

export type AnchorTarget = { path: string; fragment: string };
export type DocSection = { title: string; anchor: string; tokens: Token[] };

/** Allocate non-empty, linear-time unique heading IDs across numbered suffixes.
 * Emoji- or punctuation-only headings fall back to `section` instead of `""` or `"-"`. */
export function slugger() {
  const used = new Set<string>();
  const next = new Map<string, number>();
  return (text: string) => {
    const stripped = text.toLowerCase().replace(/[^\p{L}\p{N}\s_-]/gu, '').trim().replace(/\s/g, '-');
    const base = /[\p{L}\p{N}]/u.test(stripped) ? stripped : 'section';
    if (!used.has(base)) {
      used.add(base);
      return base;
    }
    let n = next.get(base) ?? 1;
    while (used.has(`${base}-${n}`)) n++;
    next.set(base, n + 1);
    const id = `${base}-${n}`;
    used.add(id);
    return id;
  };
}

export function routeName(path: string): string {
  if (path === '/') return 'home';
  return path.split(/[/-]/).filter(Boolean).map((w, i) => (i ? w[0].toUpperCase() + w.slice(1) : w)).join('');
}

/** Allocate unique Contract route identifiers so camel-cased collisions such as
 * `heading-1` and `heading1` stay distinct. */
export function routeNamer() {
  const used = new Set<string>();
  const next = new Map<string, number>();
  return (path: string, fixed?: string): string => {
    const base = fixed ?? routeName(path);
    if (!used.has(base)) {
      used.add(base);
      return base;
    }
    let n = next.get(base) ?? 2;
    while (used.has(`${base}_${n}`)) n++;
    next.set(base, n + 1);
    const name = `${base}_${n}`;
    used.add(name);
    return name;
  };
}

/** Partition a Markdown document into its intro, optional split `##` sections, and
 * authored-anchor -> `{ path, fragment }` map where `fragment` is the exact ID
 * emitted on the destination page. Skipped H1 and split-section H2 titles reserve
 * no IDs on their rendered pages. */
export function splitDocHeadings(
  tokens: Token[],
  navPath: string,
  split: boolean,
  plainText: (tokens: Token[] | undefined) => string,
) {
  const docSlug = slugger();
  let pageSlug = slugger();
  const anchors = new Map<string, AnchorTarget>();
  const intro: Token[] = [];
  const parts: DocSection[] = [];
  let title = '';
  for (const t of tokens) {
    if (t.type === 'heading') {
      const text = plainText((t as Tokens.Heading).tokens);
      if (t.depth === 1) {
        if (!title) title = text;
      } else if (split && t.depth === 2) {
        const anchor = docSlug(text);
        parts.push({ title: text, anchor, tokens: [] });
        pageSlug = slugger();
        anchors.set(anchor, { path: `${navPath}/${anchor}`, fragment: '' });
      } else {
        const authored = docSlug(text);
        const fragment = pageSlug(text);
        const current = parts.at(-1);
        const path = split && current ? `${navPath}/${current.anchor}` : navPath;
        anchors.set(authored, { path, fragment });
      }
    }
    (parts.at(-1)?.tokens ?? intro).push(t);
  }
  return { title, intro, parts, anchors };
}

/** Resolve an authored document anchor to the destination route path and rendered fragment. */
export function resolveAnchor(
  navPath: string,
  split: boolean,
  anchors: Map<string, AnchorTarget>,
  anchor: string,
  skippedSections: ReadonlySet<string>,
): { href: string; ok: boolean } {
  if (!anchor) return { href: navPath, ok: true };
  const dest = anchors.get(anchor);
  if (!dest) return { href: `${navPath}#${anchor}`, ok: false };
  if (split && skippedSections.has(anchor)) return { href: navPath, ok: true };
  return { href: dest.fragment ? `${dest.path}#${dest.fragment}` : dest.path, ok: true };
}
