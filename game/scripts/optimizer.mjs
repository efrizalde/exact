import { assertBunVersion } from '../web/bun-pin.mjs';
assertBunVersion();
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { copyFile, mkdir, mkdtemp, readFile, rename, rm, writeFile } from 'node:fs/promises';
import { rmSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { homedir, tmpdir } from 'node:os';
import { dirname, join } from 'node:path';

const VERSION = 133;
const TAG = `version_${VERSION}`;
export const OPTIMIZER_VERSION = `wasm-opt version ${VERSION} (${TAG})`;
export function assertOptimizerVersion(version) {
  assert.equal(version.trim(), OPTIMIZER_VERSION, `delivery optimizer version differs; fix: install wasm-opt ${VERSION}`);
}
// Take the archive checksum from the release and hash each runtime file in that verified archive.
const RELEASE = `https://github.com/WebAssembly/binaryen/releases/download/${TAG}`;
function pin(target, archiveHash, executable, executableHash, libraries = {}) {
  const archive = [`binaryen-${TAG}-${target}.tar.gz`, archiveHash];
  return { archive, executable, files: { [executable]: executableHash, ...libraries } };
}
export const OPTIMIZERS = {
  'linux-x64': pin(
    'x86_64-linux', '2dc9c7813f5375db93d96ead4b78222fcc3e2677bbb832297af4797782a37489',
    'bin/wasm-opt', '8f25e9fd5db0fc5f210003aaa432922feb2e52d309e430def2f929e34da9466b',
  ),
  'darwin-arm64': pin(
    'arm64-macos', 'ad66da82ac13f163e424b1643f16c6dfcccc98b5966296b43e52d3cab04f84a8',
    'bin/wasm-opt', '81041e09f332df94db1c2009a64d8f3b85f0431a2c920ccd014d3ceebb343402',
    { 'lib/libbinaryen.dylib': '61055e190d84d5db6d1dec63456e0c24dad324ecfd4d2e23740dca217ed89e5a' },
  ),
  'win32-x64': pin(
    'x86_64-windows', '17a2cbeac6b5693c5fbafab3838d3c65fd9c1eb38b05f5baec6c657e8c84995b',
    'bin/wasm-opt.exe', '4217d75f81cf33c4032d82b5d531120069af1a4b43eb7737977bdb2c99a8f4ba',
  ),
};
const INSTALL = 'bun game/scripts/optimizer.mjs --install';
const HOST = `${process.platform}-${process.arch}`;
const sha256 = bytes => createHash('sha256').update(bytes).digest('hex');
export const optimizerHome = (env = process.env) => env.EXACT3_BINARYEN ?? join(homedir(), '.cache/exact3/binaryen', TAG);
function pinned(platform) {
  const row = OPTIMIZERS[platform];
  assert(row, `no pinned delivery optimizer for ${platform}; fix: add its archive and file hashes to OPTIMIZERS in game/scripts/optimizer.mjs`);
  return row;
}
/** The environment the optimizer runs in: the caller's, without the variables that tell the loader to find its library elsewhere or to load another, which would run code that was not hashed. */
export const optimizerEnv = (env = process.env) => ({ ...Object.fromEntries(Object.entries(env).filter(([name]) => !/^(DYLD_|LD_)/.test(name))), BINARYEN_CORES: '6' });
// Recheck every file on each call so a replacement cannot inherit an earlier check.
export async function resolveOptimizer(home = optimizerHome(), platform = HOST) {
  const { executable, files } = pinned(platform);
  for (const [file, hash] of Object.entries(files)) {
    const bytes = await readFile(join(home, file)).catch(() => null);
    assert(bytes, `the delivery optimizer is not installed (no ${join(home, file)}); fix: ${INSTALL}`);
    assert.equal(sha256(bytes), hash, `${join(home, file)} is not the pinned delivery optimizer; fix: ${INSTALL}`);
  }
  const path = join(home, executable);
  assertOptimizerVersion(execFileSync(path, ['--version'], { encoding: 'utf8', env: optimizerEnv() }));
  return path;
}
async function installLock(home) {
  const path = `${home}.installing`;
  for (let attempt = 0; attempt < 600; attempt++) {
    try { await mkdir(path); return path; }
    catch (error) { if (error.code !== 'EEXIST') throw error; await Bun.sleep(100); }
  }
  throw Error(`${path} stayed locked for 60 seconds; fix: confirm no installer is running, remove the lock, and repeat`);
}
/** Publishes one verified staging tree without replacing a verified installation. */
export async function publishOptimizer(staging, home, platform = HOST) {
  const lock = await installLock(home);
  try {
    const held = await resolveOptimizer(home, platform).catch(() => null);
    if (held) return held;
    await rename(home, `${staging}.replaced`).catch(error => { if (error.code !== 'ENOENT') throw error; });
    await rename(staging, home);
    return await resolveOptimizer(home, platform);
  } finally { await rm(lock, { recursive: true, force: true }); }
}
/** Fetches the release's archive, holds it to its hash before anything is unpacked, and puts the optimizer in place whole. */
export async function installOptimizer(home = optimizerHome(), platform = HOST, fetched = fetch) {
  const { archive: [name, hash], files } = pinned(platform);
  // An installation that holds is left alone: a build may be running from it.
  const held = await resolveOptimizer(home, platform).catch(() => null);
  if (held) return held;
  const response = await fetched(`${RELEASE}/${name}`);
  assert(response.ok, `${RELEASE}/${name} answered ${response.status}; fix: fetch it by hand and unpack it at ${home}`);
  const bytes = Buffer.from(await response.arrayBuffer());
  assert.equal(sha256(bytes), hash, `${name} is not the pinned archive; fix: do not unpack it, and read the release page`);
  await mkdir(dirname(home), { recursive: true });
  const staging = await mkdtemp(`${home}.staging-`);
  try {
    await writeFile(join(staging, name), bytes);
    const members = Object.keys(files).map(file => `binaryen-${TAG}/${file}`);
    execFileSync('tar', ['-xzf', name, '--strip-components', '1', ...members], { cwd: staging });
    await rm(join(staging, name));
    await resolveOptimizer(staging, platform);
    return await publishOptimizer(staging, home, platform);
  } finally {
    await rm(staging, { recursive: true, force: true });
    await rm(`${staging}.replaced`, { recursive: true, force: true });
  }
}
async function runOptimizer(path) {
  // Binaryen opens named outputs in binary mode. Windows stdout can translate LF to CRLF.
  const dir = process.platform === 'win32' ? await mkdtemp(join(tmpdir(), 'wasm-opt-')) : null;
  try {
    const output = dir ? join(dir, 'optimized.wasm') : '-';
    const child = Bun.spawn([await resolveOptimizer(), path, '-Oz', '--converge', '-g', '--reorder-functions-by-name',
      '--one-caller-inline-max-function-size=16', '--enable-bulk-memory', '--enable-sign-ext',
      '--enable-nontrapping-float-to-int', '-o', output], { stdout: 'pipe', stderr: 'pipe', env: optimizerEnv() });
    const [bytes, error] = await Promise.all([new Response(child.stdout).arrayBuffer(), new Response(child.stderr).text()]);
    assert.equal(await child.exited, 0, `delivery optimization failed: ${error.trim()}; fix: use valid Wasm with the pinned optimizer`);
    return dir ? await readFile(output) : Buffer.from(bytes);
  } finally {
    if (dir) await rm(dir, { recursive: true, force: true });
  }
}
// Another build can replace Cargo's output between inspection, optimization and delivery.
export async function ownCopy(path) {
  const own = `${path}.${process.pid}.own`;
  await copyFile(path, own);
  process.once('exit', () => rmSync(own, { force: true }));
  return own;
}
/** Checks compiler bytes before optimization and refuses changed output exports. Development returns compiler bytes. */
export async function optimizeWasm(path, development, { check = () => {}, run = runOptimizer } = {}) {
  const source = await readFile(path);
  if (development) return source;
  await check(source);
  const bytes = await run(path);
  const exports = async wasm => WebAssembly.Module.exports(await WebAssembly.compile(wasm)).sort((a, b) => a.name.localeCompare(b.name));
  assert.deepEqual(await exports(bytes), await exports(source), 'optimizer changed exports; fix: use an optimizer that preserves every export name and kind');
  return bytes;
}
if (import.meta.main) {
  if (process.argv[2] === '--install') console.log(await installOptimizer());
  else if (process.argv[2] === '--check-platform') pinned(HOST);
  else {
    assert.equal(process.argv.length, 4, `usage: bun game/scripts/optimizer.mjs <compiler.wasm> <optimized.wasm>, or ${INSTALL}`);
    await writeFile(process.argv[3], await optimizeWasm(process.argv[2], false));
  }
}
