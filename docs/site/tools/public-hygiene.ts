import { proseLines } from '../markdown-fences.ts';

export const PUBLISHED_BANNER =
  '<!-- Published on exact.expo.dev. Keep contributor notes, LLPs, and checklists in README.md or issues/. -->';

const LEADING_BANNERS = /^(?:<!--\s*Published on exact\.expo\.dev\b[^\r\n]*?-->[ \t]*(?:\r?\n)+)+/;

export function stripPublishedBanner(markdown: string): string {
  return markdown.replace(LEADING_BANNERS, '');
}

export function hasPublishedBanner(markdown: string): boolean {
  return LEADING_BANNERS.test(markdown);
}

export const AUTO_GENERATED_MAIN_SOURCES = new Set([
  '@main/cli/REFERENCE.md',
  '@main/diag/REFERENCE.md',
  '@main/contract/reference/CARD.md',
  '@main/contract/reference/DIAGNOSTICS.md',
]);

export const GOVERNANCE_REFERENCE_SOURCES = new Set([
  '@main/cli/REFERENCE.md',
  '@main/diag/REFERENCE.md',
]);

export const LEGACY_README_SOURCES = new Set([
  '@main/web/README.md',
  '@main/apps/notes/README.md',
  '@main/apps/stocktake/README.md',
]);

export type HygieneProblemKind =
  | 'todo-checkbox'
  | 'llp-citation'
  | 'internal-tracker-link'
  | 'internal-harness'
  | 'internal-rust-line-link';

export type HygieneProblem = {
  kind: HygieneProblemKind;
  line: number;
  snippet: string;
};

export const LEGACY_LEAK_CEILING: Record<string, Partial<Record<HygieneProblemKind, number>>> = {
  '@main/apps/notes/README.md': { 'internal-harness': 1 },
  '@main/modules/AUTHORING.md': { 'llp-citation': 1 },
  '@main/game/GUIDE.md': { 'llp-citation': 4 },
};

const TODO_CHECKBOX = /^(?:\s*>)*\s*(?:[-*+]|\d{1,9}[.)])\s+\[\s\]/;
const LLP_CITATION = /(?:\bLLP\s+\d+(?:\.\d+)*\b|(?:^|[\s(`"'])(?:\.\.\/)*llp\/[a-zA-Z0-9._-]+)/;
const INTERNAL_TRACKER_LINK = /(?:^|[\s(`"'])(?:\.\.\/)*issues\/[^\s)'"]+\.md\b|\bdiary\.md\b|\bissues\.md\b/;
const INTERNAL_HARNESS =
  /\bEXACT_BLESS\b|\bcensus_tests\b|\bpieces\.toml\b|\bowners\.toml\b|\bscripts\/gate\b|\bscripts\/queue\b|\bcargo test -p exact-/;
const INTERNAL_RUST_LINE_LINK = /\]\([^)]*\.rs#L\d+[^)]*\)/;

export function validatePublishedNavSource(source: string): string | null {
  if (source.startsWith('@main/') && /(?:^|\/)README\.md$/i.test(source) && !LEGACY_README_SOURCES.has(source)) {
    return `${source}: do not publish a crate or app README.md directly on exact.expo.dev. Move user-facing docs into a dedicated guide or docs/site/pages/.`;
  }
  return null;
}

export function exceededCeilingProblems(
  problems: HygieneProblem[],
  ceilings: Partial<Record<HygieneProblemKind, number>>,
): { kind: HygieneProblemKind; count: number; allowed: number; items: HygieneProblem[] }[] {
  const byKind = new Map<HygieneProblemKind, HygieneProblem[]>();
  for (const problem of problems) {
    const list = byKind.get(problem.kind) ?? [];
    list.push(problem);
    byKind.set(problem.kind, list);
  }
  const exceeded: { kind: HygieneProblemKind; count: number; allowed: number; items: HygieneProblem[] }[] = [];
  for (const [kind, items] of byKind) {
    const allowed = ceilings[kind] ?? 0;
    if (items.length > allowed) {
      exceeded.push({ kind, count: items.length, allowed, items });
    }
  }
  return exceeded;
}

export function findHygieneProblems(markdown: string, source: string): HygieneProblem[] {
  const body = stripPublishedBanner(markdown);
  const removed = markdown.slice(0, markdown.length - body.length);
  const bannerLines = removed ? removed.split(/\r?\n/).length - 1 : 0;
  const lines = body.split(/\r?\n/);
  const proseIndexSet = new Set(proseLines(lines).indices);
  const skipGovernancePatterns = GOVERNANCE_REFERENCE_SOURCES.has(source);
  const problems: HygieneProblem[] = [];

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const lineNumber = i + 1 + bannerLines;
    const snippet = line.trim().slice(0, 120);

    if (proseIndexSet.has(i) && TODO_CHECKBOX.test(line)) {
      problems.push({ kind: 'todo-checkbox', line: lineNumber, snippet });
    }
    if (skipGovernancePatterns) continue;

    const compilerReport = source === '@main/contract/reference/DIAGNOSTICS.md'
      && !proseIndexSet.has(i) && /^(?:\d+:\d+ )?\[[\w-]+\] /.test(line);
    if (!compilerReport && LLP_CITATION.test(line)) {
      problems.push({ kind: 'llp-citation', line: lineNumber, snippet });
    }
    if (INTERNAL_TRACKER_LINK.test(line)) {
      problems.push({ kind: 'internal-tracker-link', line: lineNumber, snippet });
    }
    if (INTERNAL_HARNESS.test(line)) {
      problems.push({ kind: 'internal-harness', line: lineNumber, snippet });
    }
    if (INTERNAL_RUST_LINE_LINK.test(line)) {
      problems.push({ kind: 'internal-rust-line-link', line: lineNumber, snippet });
    }
  }

  return problems;
}
