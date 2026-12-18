import { expect, test } from 'bun:test';
import { statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import workflow from '../../../.github/workflows/docs.yml';
import { sections } from '../constants/navigation.ts';

const repoRoot = resolve(import.meta.dir, '../../..');
const guides = new Set<string>();
// The generator reads every source before it filters out hidden pages.
for (const { pages } of sections) {
  for (const { source } of pages) {
    if (source.startsWith('@main/')) guides.add(source.slice('@main/'.length));
  }
}

test('each @main/ source in navigation.ts is a file', () => {
  expect(guides.size).toBeGreaterThan(0);
  const missing = [...guides].filter(path => !statSync(join(repoRoot, path), { throwIfNoEntry: false })?.isFile());
  expect(missing).toEqual([]);
});

for (const event of ['push', 'pull_request'] as const) {
  test(`docs.yml on.${event}.paths matches the site inputs and @main/ guides`, () => {
    const expected = ['docs/**', 'modules/registry/declarations/**', 'package.json', '.github/workflows/docs.yml', ...guides];
    expect(workflow.on[event].paths.toSorted()).toEqual(expected.sort());
  });
}
