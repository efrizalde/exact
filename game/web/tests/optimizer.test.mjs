import assert from 'node:assert/strict';
import { appendFile, copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'bun:test';
import { assertOptimizerVersion, optimizeWasm, OPTIMIZER_VERSION } from '../build.mjs';
import { installOptimizer, OPTIMIZERS, optimizerEnv, publishOptimizer, resolveOptimizer } from '../../scripts/optimizer.mjs';
import { assertLedger, ledger, stripNames } from '../build-ledger.mjs';
import * as build from '../build.mjs';

const files = Object.keys(OPTIMIZERS[`${process.platform}-${process.arch}`]?.files ?? {});
const executable = join('bin', process.platform === 'win32' ? 'wasm-opt.exe' : 'wasm-opt');
async function copyOptimizer(home, copy) {
  for (const file of files) {
    await mkdir(dirname(join(copy, file)), { recursive: true });
    await copyFile(join(home, file), join(copy, file));
  }
}

const moduleOf = value => Buffer.from([
  0, 97, 115, 109, 1, 0, 0, 0,
  1, 5, 1, 96, 0, 1, 127,
  3, 2, 1, 0,
  7, 10, 1, 6, 97, 110, 115, 119, 101, 114, 0, 0,
  10, 6, 1, 4, 0, 65, value, 11,
]);

test('delivery optimization preserves the export, result and shipped ledger', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'game-optimizer-'));
  const path = join(dir, 'module.wasm');
  const accept = async (value, rename = false) => {
    const source = moduleOf(value);
    if (rename) source[source.indexOf(Buffer.from('answer'))] = 98;
    await writeFile(path, source);
    const named = await optimizeWasm(path, false), bytes = stripNames(named);
    const instance = await WebAssembly.instantiate(bytes);
    assert.deepEqual(Object.keys(instance.instance.exports), ['answer'], 'different exports');
    assert.equal(instance.instance.exports.answer(), 42, 'different answer');
    assertLedger(ledger(named), bytes);
  };
  try {
    await accept(42);
    await assert.rejects(accept(43), /different answer/);
    await assert.rejects(accept(42, true), /different exports/);
    await writeFile(path, moduleOf(42));
    assert.deepEqual(await optimizeWasm(path, true), await readFile(path));
    await writeFile(path, Buffer.from('invalid module'));
    await assert.rejects(optimizeWasm(path, false));
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test('the optimizer platform probe can admit a host before installing its files', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'absent-optimizer-'));
  try {
    const result = Bun.spawnSync([process.execPath, 'game/scripts/optimizer.mjs', '--check-platform'], {
      env: { ...process.env, EXACT3_BINARYEN: dir },
    });
    if (OPTIMIZERS[`${process.platform}-${process.arch}`]) assert.equal(result.exitCode, 0, result.stderr.toString());
    else assert.match(result.stderr.toString(), /no pinned delivery optimizer/);
  } finally { await rm(dir, { recursive: true, force: true }); }
});

test('delivery optimization refuses an unpinned tool version', () => {
  assertOptimizerVersion(OPTIMIZER_VERSION);
  assert.throws(() => assertOptimizerVersion('wasm-opt version 132'), /fix: install wasm-opt 133/);
});

test('Windows x64 checks the Binaryen archive and wasm-opt.exe before running it', async () => {
  const home = await mkdtemp(join(tmpdir(), 'windows optimizer '));
  try {
    await assert.rejects(installOptimizer(home, 'win32-x64', async url => {
      assert.equal(url, 'https://github.com/WebAssembly/binaryen/releases/download/version_133/binaryen-version_133-x86_64-windows.tar.gz');
      return new Response('replacement');
    }), /is not the pinned archive/);
    await mkdir(join(home, 'bin'));
    await writeFile(join(home, 'bin/wasm-opt.exe'), 'replacement');
    await assert.rejects(resolveOptimizer(home, 'win32-x64'), /wasm-opt\.exe is not the pinned delivery optimizer/);
  } finally {
    await rm(home, { recursive: true, force: true });
  }
});

test('the optimizer is the pinned binary by content, not by what it calls itself or where it is found', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'game-optimizer-pin-'));
  try {
    await assert.rejects(resolveOptimizer(dir), /is not installed .*fix: bun game\/scripts\/optimizer.mjs --install/);
    // A shell script can print the expected version without being the pinned executable.
    await mkdir(join(dir, 'bin'));
    await writeFile(join(dir, executable), `#!/bin/sh\necho '${OPTIMIZER_VERSION}'\n`, { mode: 0o755 });
    await assert.rejects(resolveOptimizer(dir), /is not the pinned delivery optimizer; fix: bun game\/scripts\/optimizer.mjs --install/);
    await assert.rejects(resolveOptimizer(dir, 'plan9-mips'), /no pinned delivery optimizer for plan9-mips/);
    // The loader is told nothing by the caller's environment: a library found elsewhere would not be the one hashed.
    assert.deepEqual(Object.keys(optimizerEnv({ PATH: '/bin', DYLD_LIBRARY_PATH: '/x', DYLD_INSERT_LIBRARIES: '/y', LD_PRELOAD: '/z' })).sort(), ['BINARYEN_CORES', 'PATH']);
    // An installation that holds is left as it is, and nothing is fetched.
    const installed = await resolveOptimizer();
    assert.equal(await installOptimizer(undefined, undefined, () => assert.fail('fetched over an installation that holds')), installed);
    const copy = join(dir, 'copy');
    const home = dirname(dirname(installed));
    await copyOptimizer(home, copy);
    assert.equal(await resolveOptimizer(copy), join(copy, executable));
    for (const file of files) {
      await appendFile(join(copy, file), 'x');
      await assert.rejects(resolveOptimizer(copy), /is not the pinned delivery optimizer/);
      await copyFile(join(home, file), join(copy, file));
    }
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test('a delayed optimizer publisher keeps an installation another caller completed', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'game-optimizer-publish-'));
  const home = join(dir, 'home'), winner = join(dir, 'winner'), delayed = join(dir, 'delayed');
  const installed = dirname(dirname(await resolveOptimizer()));
  const stage = async (path, marker) => {
    await copyOptimizer(installed, path);
    await writeFile(join(path, marker), marker);
  };
  try {
    await stage(winner, 'winner');
    await stage(delayed, 'delayed');
    await publishOptimizer(winner, home);
    await publishOptimizer(delayed, home);
    assert(await Bun.file(join(home, 'winner')).exists(), 'the delayed publisher replaced the installation already in use');
    assert(!await Bun.file(join(home, 'delayed')).exists());
    await resolveOptimizer(home);
  } finally { await rm(dir, { recursive: true, force: true }); }
});

test('the helper refuses changed output exports, including their kinds', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'game-optimizer-output-'));
  const path = join(dir, 'module.wasm'), source = moduleOf(42);
  try {
    await writeFile(path, source);
    const changed = Buffer.from(source);
    changed[changed.indexOf(Buffer.from('answer'))] = 98;
    await assert.rejects(optimizeWasm(path, false, { run: async () => changed }), /optimizer changed exports/);
    const memory = Buffer.from([0, 97, 115, 109, 1, 0, 0, 0, 5, 3, 1, 0, 1,
      7, 10, 1, 6, 97, 110, 115, 119, 101, 114, 2, 0]);
    await assert.rejects(optimizeWasm(path, false, { run: async () => memory }), /optimizer changed exports/);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

const u = n => n < 128 ? [n] : [(n & 127) | 128, ...u(n >>> 7)];
const section = (id, bytes) => [id, ...u(bytes.length), ...bytes];
const string = s => [...u(s.length), ...Buffer.from(s)];
const duplicate = (forbidden, first = 'allowed::body') => {
  const names = [first, forbidden, '<exact_game_session::Session>::call_driver'];
  return Buffer.from([0, 97, 115, 109, 1, 0, 0, 0,
    ...section(1, [1, 96, 0, 1, 127]), ...section(3, [3, 0, 0, 0]),
    ...section(7, [3, ...['a', 'b', 'driver'].flatMap((n, i) => [...string(n), 0, i])]),
    ...section(10, [3, 4, 0, 65, 42, 11, 4, 0, 65, 42, 11, 4, 0, 65, 43, 11]),
    ...section(0, [...string('name'), ...section(1, [3, ...names.flatMap((n, i) => [i, ...string(n)])])]),
  ]);
};

test('an over-budget ordered map does not hide other function limits', () => {
  const bytes = duplicate('alloc::collections::btree::map::insert', 'core::fmt::float::format');
  const game = { name: 'fixture', allowances: { stable: { ordered: 0 } } };
  assert.throws(() => build.assertCompilerLinks(bytes, { game, kind: 'stable' }), error => {
    assert.match(error.message, /ordered map function bodies.*shared engine index/);
    assert.match(error.message, /4 bytes +alloc::collections::btree::map::insert/);
    assert.match(error.message, /float formatting function bodies/);
    assert.match(error.message, /4 bytes +core::fmt::float::format/);
    return true;
  });
});

test('compiler link checks refuse forbidden duplicates the optimizer merges', async () => {
  const dir = await mkdtemp(join(tmpdir(), 'game-optimizer-links-')), path = join(dir, 'module.wasm');
  const context = { game: { name: 'fixture', tier: 'simple', dir: 'fixture' }, kind: 'nightly', sidecar: {}, heard: false };
  try {
    for (const [name, refusal] of [
      ['alloc::collections::btree::map::insert', /standard ordered map/],
      ['core::fmt::float::format', /float formatting/],
      ['exact_game_core::authoring::describe::run', /authoring description/],
      ['exact_game_input::hub::raw', /device rules/],
      ['exact_game_clips::sample', /tier simple/],
      ['exact_game_post::prepare', /effect-free wasm/],
      ['exact_game_session::deliver::read', /delivery queue/],
    ]) {
      await writeFile(path, duplicate(name));
      const optimized = await optimizeWasm(path, false);
      assert(!ledger(optimized).functions.some(f => f.name === name), 'the real optimizer merges the forbidden duplicate');
      await assert.rejects(optimizeWasm(path, false, { check: bytes => build.assertCompilerLinks(bytes, context) }), refusal);
    }
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
