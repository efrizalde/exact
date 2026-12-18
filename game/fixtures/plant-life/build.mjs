// Builds Plant Life's page from nothing: writes the art into `assets/art`
// (`art/art.mjs`), holds what it wrote to the corpus's pin (`art/pin.mjs`), then
// runs the common page build with the arguments given, from any directory:
// `bun game/fixtures/plant-life/build.mjs [--development | --toolchain stable] [--check] [--serve]`.
import { assertBunVersion } from '../../web/bun-pin.mjs';
import { join, resolve } from 'node:path';
import { readFileSync, writeFileSync } from 'node:fs';
import assert from 'node:assert/strict';
import { make } from './art/pin.mjs';

assertBunVersion();
const contract = process.argv.includes('--contract');
const root = join(import.meta.dir, '../../..');
if (process.argv.includes('--window') || contract) {
  const nativeProfile = process.argv.includes('--release') ? ['--release'] : [];
  const art = Bun.spawnSync(['sh', 'game/fixtures/plant-life/scripts/art', ...nativeProfile], { cwd: root, stdio: ['inherit', 'inherit', 'inherit'] });
  if (art.exitCode) process.exit(art.exitCode);
  const directory = resolve(import.meta.dir, 'target/art'), bytes = readFileSync(`${directory}/description`);
  const env = { ...process.env, EXACT_LOOK_ROWS_EXACT_GAME_PLANT_LIFE: `${directory}/looks.rs`, EXACT_LOOK_DESCRIPTION_EXACT_GAME_PLANT_LIFE: bytes.readBigUInt64LE(bytes.length - 8).toString() };
  if (contract) {
    const checked = Bun.spawnSync(['cargo', 'test', ...nativeProfile, '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-plant-life', '--test', 'build_contract', '--', '--ignored', '--nocapture'], { cwd: root, env, stdio: ['inherit', 'inherit', 'inherit'] });
    assert.equal(checked.exitCode, 0, 'the actual package starts from its bake and refuses an undeclared read');
    const stale = `${directory}/stale.rs`, source = readFileSync(env.EXACT_LOOK_ROWS_EXACT_GAME_PLANT_LIFE, 'utf8');
    writeFileSync(stale, source.replace(/^(\("[^"]+", )\d+/, (_, prefix) => `${prefix}0`));
    const refused = Bun.spawnSync(['cargo', 'check', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-plant-life', '--lib', '--release', '--target', 'wasm32-unknown-unknown'], { cwd: root, env: { ...env, EXACT_LOOK_ROWS_EXACT_GAME_PLANT_LIFE: stale } });
    assert.notEqual(refused.exitCode, 0, 'a stale Plant Life bake compiled');
    assert.match(refused.stdout.toString() + refused.stderr.toString(), /look rows name another description/);
    console.log('PASS Plant Life package bake contract');
    process.exit(0);
  }
  const buildFlags = ['--release', '--gallery'];
  // Only a held run needs the host to opt in to a window.
  if (!process.argv.includes('--held')) buildFlags.push('--window');
  const args = process.argv.slice(2).filter(a => !buildFlags.includes(a));
  const bake = Bun.spawnSync(['cargo', 'run', ...nativeProfile, '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-plant-life', '--example', 'bake_shaders'], { cwd: root, env, stdio: ['inherit', 'inherit', 'inherit'] });
  if (bake.exitCode) process.exit(bake.exitCode);
  const run = Bun.spawnSync(['cargo', 'run', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-plant-life', ...nativeProfile, ...(process.argv.includes('--gallery') ? ['--example', 'gallery'] : []), '--', ...args], { cwd: root, env, stdio: ['inherit', 'inherit', 'inherit'] });
  process.exit(run.exitCode ?? 1);
}
await import('../../web/bundler-pin.mjs'); // Refuse a mismatched bundler before rewriting the art.
make(join(import.meta.dir, 'assets/art'));
const args = [process.execPath, 'game/web/build.mjs', '--game', 'plant-life', ...process.argv.slice(2)];
const build = Bun.spawnSync(args, { cwd: root, stdio: ['inherit', 'inherit', 'inherit'] });
process.exit(build.exitCode ?? 1);
