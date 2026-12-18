import { afterEach, describe, expect, test } from 'bun:test';
import {
  existsSync,
  lstatSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { buildCacheKey, devCacheRoot, snapshotCargoEnv } from '../build-cache.mjs';
import { readGame, resolvedPackages } from '../line.mjs';
import { captureSnapshot, copyGenerationArtifacts } from '../snapshot.mjs';

const ENGINE = resolve(import.meta.dir, '../../..');
const STARTER = join(ENGINE, 'game/starter/2d');
const temps = [];
const makeTemp = prefix => {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  temps.push(dir);
  return dir;
};

afterEach(() => {
  while (temps.length) rmSync(temps.pop(), { recursive: true, force: true });
});

describe('Slice 2 fixed-path frozen snapshots and build cache (LLP 1229 D4)', () => {
  test('workspace-member snapshot synthesizes standalone Cargo.toml with engine symlink and preserves mtimes', async () => {
    const cache = makeTemp('exact-snap-');
    const snapDir = join(cache, 'snapshot');
    const game = readGame(STARTER);
    expect(game.own).toBe(false);

    const first = captureSnapshot(game, snapDir);
    expect(first.filesChanged).toBeGreaterThan(0);
    expect(first.filesDeleted).toBe(0);
    expect(lstatSync(join(snapDir, 'engine')).isSymbolicLink()).toBe(true);
    expect(realpathSync(join(snapDir, 'engine'))).toBe(realpathSync(ENGINE));

    const manifest = readFileSync(first.manifestPath, 'utf8');
    expect(manifest).toContain('[workspace]');
    expect(manifest).toContain('[package.metadata.exact-game]');
    const frozen = readGame(snapDir);
    expect(resolvedPackages(frozen).some(p => p.manifest === frozen.file)).toBe(true);
    expect(existsSync(join(snapDir, 'rust-toolchain.toml'))).toBe(true);

    const libPath = join(snapDir, 'src/lib.rs');
    const mtime1 = statSync(libPath).mtimeMs;
    await Bun.sleep(15);

    const second = captureSnapshot(game, snapDir);
    expect(second.digest).toBe(first.digest);
    expect(second.filesChanged).toBe(0);
    expect(second.filesDeleted).toBe(0);
    expect(statSync(libPath).mtimeMs).toBe(mtime1);

    const lock = join(snapDir, 'Cargo.lock');
    writeFileSync(lock, readFileSync(join(ENGINE, 'game/Cargo.lock')));
    const repaired = captureSnapshot(game, snapDir);
    expect(repaired.digest).toBe(first.digest);
    expect(repaired.filesChanged).toBe(1);
  });

  test('snapshot isolates mid-build edits and mirrors deletions cleanly (Law 7)', () => {
    const work = makeTemp('exact-live-');
    const cache = makeTemp('exact-snap-');
    const snapDir = join(cache, 'snapshot');
    writeFileSync(join(work, 'Cargo.toml'), '[package]\nname = "demo"\n');
    writeFileSync(join(work, 'a.txt'), 'v1');
    writeFileSync(join(work, 'b.txt'), 'keep');
    const fakeGame = { dir: work, own: true, engine: ENGINE, name: 'demo' };

    const s1 = captureSnapshot(fakeGame, snapDir);
    // Live edit + restore does not mutate the already-captured snapshot bytes until next capture.
    writeFileSync(join(work, 'a.txt'), 'v2-during-build');
    expect(readFileSync(join(snapDir, 'a.txt'), 'utf8')).toBe('v1');

    // Next snapshot captures edit and mirrors file deletion.
    rmSync(join(work, 'b.txt'));
    const s2 = captureSnapshot(fakeGame, snapDir);
    expect(s2.digest).not.toBe(s1.digest);
    expect(s2.filesChanged).toBe(1);
    expect(s2.filesDeleted).toBe(1);
    expect(readFileSync(join(snapDir, 'a.txt'), 'utf8')).toBe('v2-during-build');
    expect(existsSync(join(snapDir, 'b.txt'))).toBe(false);
  });

  test('immutable generation directories survive source deletion for back rollback (O11)', () => {
    const cache = makeTemp('exact-gen-');
    const built = join(cache, 'built.wasm');
    writeFileSync(built, Buffer.from([0x00, 0x61, 0x73, 0x6d]));
    const gen1 = join(cache, 'gen/1');
    const res = copyGenerationArtifacts([{ from: built, to: 'fixture.wasm' }], gen1);
    expect(res.files).toEqual([join(gen1, 'fixture.wasm')]);
    rmSync(built);
    expect(readFileSync(join(gen1, 'fixture.wasm'))).toEqual(Buffer.from([0x00, 0x61, 0x73, 0x6d]));
  });

  test('buildCacheKey and devCacheRoot stay strictly outside game/ and preserve cargoEnv isolation', () => {
    const k1 = buildCacheKey({ engineCommit: 'a'.repeat(40), profile: 'dev', target: 'wasm32' });
    const k2 = buildCacheKey({ engineCommit: 'b'.repeat(40), profile: 'dev', target: 'wasm32' });
    expect(k1).not.toBe(k2);
    expect(k1).toHaveLength(16);

    const root = devCacheRoot(STARTER, { EXACT_GAME_DEV_CACHE: '/tmp/exact-dev-test-cache' });
    expect(root.startsWith('/tmp/exact-dev-test-cache/')).toBe(true);
    expect(root.includes('/game/')).toBe(false);

    const env = snapshotCargoEnv(
      { dir: STARTER, own: false, name: 'exact-game-starter-2d' },
      { targetDir: '/tmp/exact-target', env: { PATH: '/usr/bin', RUSTFLAGS: '-C bad' } },
    );
    expect(env.CARGO_TARGET_DIR).toBe('/tmp/exact-target');
    expect(env.RUSTFLAGS).toBeUndefined();
    expect(env.CARGO_ENCODED_RUSTFLAGS).toBe('');
  });
});
