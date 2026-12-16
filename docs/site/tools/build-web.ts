import { execFileSync } from 'node:child_process';
import { existsSync, rmSync } from 'node:fs';
import { resolve } from 'node:path';

const SITE = resolve(import.meta.dir, '..');
const REPO = resolve(SITE, '../..');

const outFlag = process.argv.indexOf('--out');
const outDir = resolve(SITE, outFlag >= 0 && process.argv[outFlag + 1] ? process.argv[outFlag + 1] : 'dist');
if (!outDir.startsWith(`${SITE}/`)) throw new Error(`refusing to remove output outside docs/site: ${outDir}`);
if (existsSync(outDir)) rmSync(outDir, { recursive: true, force: true });

const candidates = [
  process.env.EXACT_BIN,
  resolve(REPO, 'target/release/exact'),
  resolve(REPO, 'target/debug/exact'),
].filter((p): p is string => Boolean(p));

const bin = candidates.find(p => existsSync(p));
if (bin) {
  execFileSync(bin, ['--static-web', 'build', SITE, '--out', outDir], { cwd: REPO, stdio: 'inherit' });
} else {
  execFileSync('cargo', ['run', '--locked', '-p', 'exact-cli', '--bin', 'exact', '--', '--static-web', 'build', SITE, '--out', outDir], { cwd: REPO, stdio: 'inherit' });
}
