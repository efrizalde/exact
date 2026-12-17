import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';

const repo = resolve(import.meta.dir, '../../..');
const rootToml = Bun.TOML.parse(readFileSync(join(repo, 'Cargo.toml'), 'utf8')) as {
  workspace?: { dependencies?: Record<string, unknown> };
};
const wsDeps = rootToml.workspace?.dependencies ?? {};
const wsPaths: Record<string, string> = {};
for (const [name, spec] of Object.entries(wsDeps)) {
  if (spec && typeof spec === 'object' && 'path' in spec && typeof spec.path === 'string') {
    wsPaths[name] = resolve(repo, spec.path);
  }
}

const seen = new Set<string>();
function walk(dir: string) {
  const abs = resolve(dir);
  if (seen.has(abs)) return;
  const manifest = join(abs, 'Cargo.toml');
  if (!existsSync(manifest)) return;
  seen.add(abs);
  const data = Bun.TOML.parse(readFileSync(manifest, 'utf8')) as {
    dependencies?: Record<string, unknown>;
    'build-dependencies'?: Record<string, unknown>;
    target?: Record<string, { dependencies?: Record<string, unknown>; 'build-dependencies'?: Record<string, unknown> }>;
  };
  const groups = [
    data.dependencies,
    data['build-dependencies'],
    ...Object.values(data.target ?? {}).flatMap(t => [t?.dependencies, t?.['build-dependencies']]),
  ];
  for (const group of groups) {
    if (!group || typeof group !== 'object') continue;
    for (const [name, spec] of Object.entries(group)) {
      if (!spec || typeof spec !== 'object') continue;
      if ('path' in spec && typeof spec.path === 'string') {
        walk(join(abs, spec.path));
      } else if ('workspace' in spec && spec.workspace && wsPaths[name]) {
        walk(wsPaths[name]);
      }
    }
  }
}

walk(join(repo, 'cli'));
const dirs = [...seen].map(d => relative(repo, d)).sort();
const raw = execFileSync(
  'git',
  ['ls-files', '-s', '--', 'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', 'contract/reference', ...dirs],
  { cwd: repo, encoding: 'utf8', maxBuffer: 32 * 1024 * 1024 },
);
const entries = raw
  .split('\n')
  .filter(line => line.length > 0 && !(line.endsWith('.md') && !line.includes('\tcontract/')));

const hash = createHash('sha256').update(entries.join('\n')).digest('hex').slice(0, 24);

function isCliInput(path: string): boolean {
  if (path === 'Cargo.toml' || path === 'Cargo.lock' || path === 'rust-toolchain.toml') return true;
  if (path.endsWith('.rs') || path.endsWith('/Cargo.toml')) return true;
  if (path === 'contract/reference' || path.startsWith('contract/reference/')) return true;
  if (path.endsWith('.md') && !path.startsWith('contract/')) return false;
  return dirs.some(dir => path === dir || path.startsWith(`${dir}/`));
}

function canReuseFallback(): boolean {
  if (process.env.GITHUB_EVENT_NAME !== 'pull_request') return false;
  const parents = execFileSync('git', ['rev-list', '--parents', '-n', '1', 'HEAD'], {
    cwd: repo,
    encoding: 'utf8',
  })
    .trim()
    .split(/\s+/);
  if (parents.length < 3) return false;
  const changed = execFileSync('git', ['diff', '--name-only', parents[1], 'HEAD'], {
    cwd: repo,
    encoding: 'utf8',
  })
    .split('\n')
    .filter(Boolean);
  return changed.every(path => !isCliInput(path));
}

console.log(`hash=${hash}`);
console.log(`allow_fallback=${canReuseFallback()}`);
