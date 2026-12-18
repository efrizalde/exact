// Stable keyed Cargo build cache and incremental single-crate compilation for `game dev`
// (LLP 1183.008.007 U6, LLP 1183.009 O17, LLP 1229 D4 Slice 2).
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, realpathSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';
import { cargoEnv } from './line.mjs';

export const DEFAULT_BUILD_JOBS = '4';

/** Short deterministic key for a build configuration `(engineCommit, profile, target)`. */
export function buildCacheKey({ engineCommit, profile = 'dev', target = 'host' }) {
  return createHash('sha256')
    .update(`${engineCommit}\0${profile}\0${target}`)
    .digest('hex')
    .slice(0, 16);
}

/**
 * Root cache directory for a game's dev snapshots, keyed target dirs, and immutable generations.
 * Lives strictly outside `game/` so it never dirties `line.mjs` `OUTPUTS.names` or `fs.watch`.
 */
export function devCacheRoot(gameDir, env = process.env) {
  const canonical = realpathSync(resolve(gameDir));
  const id = createHash('sha256').update(canonical).digest('hex').slice(0, 16);
  const base =
    env.EXACT_GAME_DEV_CACHE ||
    join(env.XDG_CACHE_HOME || join(homedir(), '.cache'), 'exact3-game-dev');
  return join(base, id);
}

/**
 * Builds the Cargo environment for compiling a frozen snapshot against a stable keyed target dir,
 * preserving `cargoEnv` isolation (`CARGO_ENCODED_RUSTFLAGS`, `--locked`, toolchain file).
 */
export function snapshotCargoEnv(game, { targetDir, flags = [], env = process.env }) {
  const base = cargoEnv({ ...game, own: true }, flags, env);
  return {
    ...base,
    CARGO_TARGET_DIR: resolve(targetDir),
    CARGO_BUILD_JOBS: env.CARGO_BUILD_JOBS ?? DEFAULT_BUILD_JOBS,
  };
}

async function runCargo({ game, snapshotDir, targetDir, env }, command, flags) {
  mkdirSync(targetDir, { recursive: true });
  const t0 = performance.now();
  const args = [
    'cargo',
    command,
    '--manifest-path',
    join(snapshotDir, 'Cargo.toml'),
    ...(existsSync(join(snapshotDir, 'Cargo.lock')) ? ['--locked'] : []),
    ...flags,
  ];
  const child = Bun.spawn(args, {
    cwd: snapshotDir,
    stdout: 'pipe',
    stderr: 'pipe',
    env: snapshotCargoEnv(game, { targetDir, env }),
  });
  const [stdout, stderr, code] = await Promise.all([
    new Response(child.stdout).text(),
    new Response(child.stderr).text(),
    child.exited,
  ]);
  const ms = Math.round((performance.now() - t0) * 100) / 100;
  return { stdout, stderr, code, ms };
}

async function build(inputs, flags, target, filename) {
  const release = inputs.profile === 'release';
  const { stdout, stderr, code, ms: compileMs } = await runCargo(inputs, 'build', [
    ...flags,
    ...(release ? ['--release'] : []),
  ]);
  const path = join(inputs.targetDir, target, release ? 'release' : 'debug', filename);
  const ok = code === 0 && existsSync(path);
  return { ok, code, compileMs, stdout, stderr, artifactPath: ok ? path : null };
}

/** Build the requested host binary, or the game's default binary. */
export function compileNativeCandidate(inputs) {
  const { binName, game } = inputs;
  const name = binName ?? game.name;
  const exe = process.platform === 'win32' ? `${name}.exe` : name;
  return build(inputs, binName ? ['--bin', binName] : [], '', exe);
}

export function compileWasmCandidate(inputs) {
  const target = 'wasm32-unknown-unknown';
  const stem = inputs.game.name.replace(/-/g, '_');
  return build(inputs, ['--target', target, '--lib'], target, `${stem}.wasm`);
}

export async function compileSchemaCandidate(inputs) {
  const { code, stderr, ms: schemaMs } = await runCargo(inputs, 'build', ['--example', 'schema', '--quiet']);
  return { ok: code === 0, stderr, schemaMs };
}

export async function generateSchemaSource(inputs) {
  const { stdout, stderr, code, ms: schemaMs } = await runCargo(inputs, 'run', [
    '--example',
    'schema',
    '--quiet',
  ]);
  const ok = code === 0 && Boolean(stdout.trim());
  return { ok, code, schemaMs, stdout, stderr, schemaSource: ok ? stdout : null };
}
