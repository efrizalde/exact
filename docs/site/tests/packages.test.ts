import { expect, test } from 'bun:test';
import { readdirSync, readFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

const repoRoot = resolve(import.meta.dir, '../../..');
const declarationsDir = join(repoRoot, 'modules/registry/declarations');
const packagesGuide = join(repoRoot, 'modules/PACKAGES.md');
const migratePage = join(repoRoot, 'docs/site/pages/migrate.md');

type Declaration = { name: string; operations: { name: string }[] };

type ParsedGuide = {
  introCount?: number;
  summaryHeadings: number;
  summaryPackages: string[];
  packagesHeadings: number;
  duplicatePackages: string[];
  operationsByPackage: Record<string, string[]>;
  unavailablePackages: string[];
};

const unquote = (text: string) => text.replaceAll('`', '').trim();

function splitTableRow(line: string): string[] {
  return line
    .trim()
    .replace(/^\|/, '')
    .replace(/\|$/, '')
    .split('|')
    .map(cell => cell.trim());
}

function isTableDelimiter(line: string, columnCount: number): boolean {
  if (!line.includes('|')) return false;
  const cells = splitTableRow(line);
  return cells.length === columnCount && cells.every(cell => /^:?-{1,}:?$/.test(cell));
}

function fenceMatch(line: string): { char: '`' | '~'; length: number } | undefined {
  const match = /^ {0,3}(`{3,}|~{3,})(.*)$/.exec(line);
  if (!match) return undefined;
  const char = match[1][0] as '`' | '~';
  if (char === '`' && match[2].includes('`')) return undefined;
  return { char, length: match[1].length };
}

function isFenceClose(line: string, fence: { char: '`' | '~'; length: number }): boolean {
  const match = /^ {0,3}(`{3,}|~{3,})[ \t]*$/.exec(line);
  return Boolean(match && match[1][0] === fence.char && match[1].length >= fence.length);
}

function stripLink(cell: string): string {
  const match = /^\[([^\]]+)\]\([^)]*\)$/.exec(cell.trim());
  return match ? match[1] : cell;
}

function declaredOperations(): Record<string, string[]> {
  const declared: Record<string, string[]> = {};
  for (const file of readdirSync(declarationsDir).filter(name => name.endsWith('.json')).sort()) {
    const { name, operations } = JSON.parse(readFileSync(join(declarationsDir, file), 'utf8')) as Declaration;
    if (Object.hasOwn(declared, name)) throw new Error(`duplicate declaration for ${name}`);
    declared[name] = operations.map(operation => operation.name).sort();
  }
  return declared;
}

function parsePackagesGuide(markdown: string): ParsedGuide {
  const lines = markdown.replaceAll('\r\n', '\n').split('\n');
  const parsed: ParsedGuide = {
    summaryHeadings: 0,
    summaryPackages: [],
    packagesHeadings: 0,
    duplicatePackages: [],
    operationsByPackage: {},
    unavailablePackages: [],
  };
  const introLines: string[] = [];
  let fence: { char: '`' | '~'; length: number } | undefined;
  let section: 'intro' | 'summary' | 'packages' | 'unavailable' | undefined = 'intro';
  let currentPackage: string[] | undefined;

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (fence) {
      if (isFenceClose(line, fence)) fence = undefined;
      continue;
    }
    const opened = fenceMatch(line);
    if (opened) {
      fence = opened;
      continue;
    }

    const heading = /^ {0,3}(#{1,6})[ \t]+(.+?)(?:[ \t]+#+[ \t]*)?$/.exec(line);
    if (heading) {
      const depth = heading[1].length;
      const text = heading[2].trim();
      if (depth === 2) {
        currentPackage = undefined;
        if (text === 'Where packages run') {
          section = 'summary';
          parsed.summaryHeadings++;
        } else if (text === 'Packages') {
          section = 'packages';
          parsed.packagesHeadings++;
        } else if (text === 'Features without a standard package') {
          section = 'unavailable';
        } else {
          section = undefined;
        }
      } else if (depth === 1) {
        if (section !== 'intro') {
          section = undefined;
          currentPackage = undefined;
        }
      } else if (section === 'packages' && depth === 3) {
        const pkg = unquote(text);
        if (Object.hasOwn(parsed.operationsByPackage, pkg)) {
          parsed.duplicatePackages.push(pkg);
          currentPackage = undefined;
        } else {
          currentPackage = parsed.operationsByPackage[pkg] = [];
        }
      }
      continue;
    }

    if (section === 'intro') {
      introLines.push(line);
      continue;
    }

    if (section === 'unavailable') {
      for (const match of line.matchAll(/@exact\/[a-z][a-z0-9-]*/g)) {
        parsed.unavailablePackages.push(match[0]);
      }
      continue;
    }

    if (line.includes('|') && i + 1 < lines.length) {
      const header = splitTableRow(line);
      if (isTableDelimiter(lines[i + 1], header.length)) {
        const rows: string[][] = [];
        let j = i + 2;
        while (
          j < lines.length &&
          lines[j].trim() !== '' &&
          lines[j].includes('|') &&
          !fenceMatch(lines[j]) &&
          !/^ {0,3}#{1,6}[ \t]/.test(lines[j])
        ) {
          rows.push(splitTableRow(lines[j]));
          j++;
        }
        i = j - 1;
        const firstColumn = unquote(header[0]);
        if (section === 'summary' && firstColumn === 'Package') {
          parsed.summaryPackages.push(...rows.map(row => unquote(stripLink(row[0]))));
        } else if (section === 'packages' && currentPackage && firstColumn === 'Operation') {
          currentPackage.push(...rows.map(row => unquote(row[0])));
        }
      }
    }
  }

  const countMatch = /\b(\d+)\s+standard packages\b/.exec(introLines.join(' '));
  if (countMatch) parsed.introCount = Number(countMatch[1]);
  for (const ops of Object.values(parsed.operationsByPackage)) ops.sort();
  return parsed;
}

function diffList(actual: string[], expected: string[], label: string): string[] {
  const errors: string[] = [];
  const seen = new Set<string>();
  const duplicates = new Set<string>();
  for (const item of actual) {
    if (seen.has(item)) duplicates.add(item);
    else seen.add(item);
  }
  const expectedSet = new Set(expected);
  for (const item of [...duplicates].sort()) errors.push(`duplicate ${label}: ${item}`);
  for (const item of expected) {
    if (!seen.has(item)) errors.push(`missing ${label}: ${item}`);
  }
  for (const item of [...seen].sort()) {
    if (!expectedSet.has(item)) errors.push(`undeclared ${label}: ${item}`);
  }
  return errors;
}

function validatePackagesGuide(markdown: string, declared: Record<string, string[]>): string[] {
  const parsed = parsePackagesGuide(markdown);
  const declaredNames = Object.keys(declared).sort();
  const errors: string[] = [];

  if (parsed.introCount === undefined) {
    errors.push('missing "<N> standard packages" count in modules/PACKAGES.md intro');
  } else if (parsed.introCount !== declaredNames.length) {
    errors.push(`intro states ${parsed.introCount} standard packages, but ${declaredNames.length} are declared`);
  }
  if (parsed.summaryHeadings === 0) errors.push('missing "## Where packages run" section');
  else if (parsed.summaryHeadings > 1) errors.push('duplicate "## Where packages run" section');
  if (parsed.packagesHeadings === 0) errors.push('missing "## Packages" section');
  else if (parsed.packagesHeadings > 1) errors.push('duplicate "## Packages" section');

  for (const pkg of parsed.duplicatePackages) {
    errors.push(`duplicate package section under ## Packages: ${pkg}`);
  }

  errors.push(...diffList(parsed.summaryPackages, declaredNames, 'package in ## Where packages run table'));
  errors.push(...diffList(Object.keys(parsed.operationsByPackage), declaredNames, 'package section under ## Packages'));

  for (const pkg of declaredNames) {
    if (Object.hasOwn(parsed.operationsByPackage, pkg)) {
      errors.push(...diffList(parsed.operationsByPackage[pkg], declared[pkg], `operation for ${pkg}`));
    }
  }

  const unavailableOverlap = new Set<string>();
  for (const pkg of parsed.unavailablePackages) {
    if (Object.hasOwn(declared, pkg)) unavailableOverlap.add(pkg);
  }
  for (const pkg of [...unavailableOverlap].sort()) {
    errors.push(`declared package still listed under ## Features without a standard package: ${pkg}`);
  }

  return errors;
}

function validateMigratePage(markdown: string, declaredNames: string[]): string[] {
  const lines = markdown.replaceAll('\r\n', '\n').split('\n');
  const paragraphs: string[] = [];
  let current: string[] = [];
  let fence: { char: '`' | '~'; length: number } | undefined;

  const flush = () => {
    if (current.length > 0) {
      paragraphs.push(current.join(' '));
      current = [];
    }
  };

  for (const line of lines) {
    if (fence) {
      if (isFenceClose(line, fence)) fence = undefined;
      continue;
    }
    const opened = fenceMatch(line);
    if (opened) {
      flush();
      fence = opened;
      continue;
    }
    if (line.trim() === '' || /^ {0,3}#{1,6}[ \t]/.test(line)) {
      flush();
      continue;
    }
    current.push(line.trim());
  }
  flush();

  const matches = paragraphs
    .map(paragraph => /Exact 3 has (\d+) `@exact\/\*` packages:([^.]+)\./.exec(paragraph))
    .filter((match): match is RegExpExecArray => match !== null);

  if (matches.length === 0) return ['missing Exact 3 @exact/* package list in docs/site/pages/migrate.md'];
  if (matches.length > 1) return ['duplicate Exact 3 @exact/* package list in docs/site/pages/migrate.md'];

  const errors: string[] = [];
  const count = Number(matches[0][1]);
  if (count !== declaredNames.length) {
    errors.push(`migrate.md states ${count} @exact/* packages, but ${declaredNames.length} are declared`);
  }
  const listed = [...matches[0][2].matchAll(/`([a-z][a-z0-9-]*)`/g)].map(match => `@exact/${match[1]}`);
  errors.push(...diffList(listed, declaredNames, 'package in docs/site/pages/migrate.md'));
  return errors;
}

test('modules/PACKAGES.md documents each declared @exact/* package and every operation it declares', () => {
  const declared = declaredOperations();
  expect(Object.keys(declared).length).toBeGreaterThan(0);
  expect(validatePackagesGuide(readFileSync(packagesGuide, 'utf8'), declared)).toEqual([]);
});

test('docs/site/pages/migrate.md lists every declared @exact/* package', () => {
  const declaredNames = Object.keys(declaredOperations()).sort();
  expect(declaredNames.length).toBeGreaterThan(0);
  expect(validateMigratePage(readFileSync(migratePage, 'utf8'), declaredNames)).toEqual([]);
});

test('seeded guide drift mutations are refused', () => {
  const declared = declaredOperations();
  const guide = readFileSync(packagesGuide, 'utf8');
  const migrate = readFileSync(migratePage, 'utf8');
  const declaredNames = Object.keys(declared).sort();

  expect(validatePackagesGuide(guide.replace('### `@exact/keyboard`\n', ''), declared)).toContain(
    'missing package section under ## Packages: @exact/keyboard',
  );
  expect(
    validatePackagesGuide(guide.replace('| `writePng` | `png: bytes` | none | `clipboard.write` |\n', ''), declared),
  ).toContain('missing operation for @exact/clipboard: writePng');
  expect(
    validatePackagesGuide(guide, { ...declared, '@exact/device': [...declared['@exact/device'], 'getBattery'].sort() }),
  ).toContain('missing operation for @exact/device: getBattery');
  expect(
    validatePackagesGuide(
      guide.replace(
        '## Features without a standard package',
        '### `@exact/maps`\n\n| Operation | Options | Result | Grants |\n|---|---|---|---|\n| `show` | none | none | none |\n\n## Features without a standard package',
      ),
      declared,
    ),
  ).toContain('undeclared package section under ## Packages: @exact/maps');
  expect(validatePackagesGuide(guide.replace('## Packages', '## Package list'), declared)).toContain(
    'missing "## Packages" section',
  );
  expect(
    validatePackagesGuide(
      guide.replace(
        '### `@exact/clipboard`',
        '### `@exact/clipboard`\n\n| Operation | Options | Result | Grants |\n|---|---|---|---|\n| `bogusOp` | none | none | none |\n\n### `@exact/clipboard`',
      ),
      declared,
    ),
  ).toContain('duplicate package section under ## Packages: @exact/clipboard');
  expect(
    validatePackagesGuide(
      `${guide}\n\n## Packages\n\n### \`@exact/clipboard\`\n\n| Operation | Options | Result | Grants |\n|---|---|---|---|\n| \`readText\` | none | none | none |\n`,
      declared,
    ),
  ).toContain('duplicate "## Packages" section');
  expect(
    validatePackagesGuide(
      guide.replace('| [`@exact/keyboard`](#exactkeyboard) | Hide the software keyboard | `dismiss` |\n', ''),
      declared,
    ),
  ).toContain('missing package in ## Where packages run table: @exact/keyboard');
  expect(
    validatePackagesGuide(
      guide
        .replace('Exact includes 13 standard packages', 'Exact includes 14 standard packages')
        .replace(
          '| [`@exact/webview`](#exactwebview) | Web view storage partitions | Refused |',
          '| [`@exact/webview`](#exactwebview) | Web view storage partitions | Refused |\n| [`@exact/maps`](#exactmaps) | Maps | Refused |',
        )
        .replace(
          '## Features without a standard package',
          '### `@exact/maps`\n\n| Operation | Options | Result | Grants |\n|---|---|---|---|\n| `show` | none | none | none |\n\n## Features without a standard package',
        ),
      { ...declared, '@exact/maps': ['show'] },
    ),
  ).toContain('declared package still listed under ## Features without a standard package: @exact/maps');
  expect(
    validatePackagesGuide(guide.replace('Exact includes 13 standard packages', 'Exact includes 12 standard packages'), declared),
  ).toContain('intro states 12 standard packages, but 13 are declared');
  expect(
    validatePackagesGuide(guide.replace('Exact includes 13 standard packages', 'Exact includes standard packages'), declared),
  ).toContain('missing "<N> standard packages" count in modules/PACKAGES.md intro');
  expect(
    validatePackagesGuide(
      guide.replace(
        '| `readText` | none | `ClipboardText` | `clipboard.read` |',
        '| `readText` | none | `ClipboardText` | `clipboard.read` |\n| `readText` | none | `ClipboardText` | `clipboard.read` |',
      ),
      declared,
    ),
  ).toContain('duplicate operation for @exact/clipboard: readText');
  expect(
    validatePackagesGuide(
      guide.replace('## Packages\n', '## Packages\n\n```md\n## Packages\n### `@exact/fake`\n```\n'),
      declared,
    ),
  ).toEqual([]);
  expect(
    validateMigratePage(migrate.replace('`keyboard`, ', ''), declaredNames),
  ).toContain('missing package in docs/site/pages/migrate.md: @exact/keyboard');
  expect(
    validateMigratePage(migrate.replace('Exact 3 has 13 `@exact/*` packages:', 'Exact 3 has 12 `@exact/*` packages:'), declaredNames),
  ).toContain('migrate.md states 12 @exact/* packages, but 13 are declared');
});
