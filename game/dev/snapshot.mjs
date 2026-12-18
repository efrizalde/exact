// Fixed-path frozen-input snapshots and immutable generation artifact copies
// (LLP 1183.008.007 U6, LLP 1183.009 O7/O11, LLP 1229 D4 Slice 2).
import { createHash } from 'node:crypto';
import * as fs from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { ownManifest, seedLock } from './new.mjs';
import { assertLock, checkCargo, readGame, sourced } from './line.mjs';

const SKIP_DIRS = new Set(['target', 'dist', 'dist-kept', 'node_modules', '.git', 'engine']);

// Source paths double as page URLs. Never follow a link while collecting
// inputs or sweeping stale snapshot files. Keep the engine link in place.
function* paths(dir, tree, prefix = '') {
  const source = tree === 'source';
  const entries = fs.readdirSync(dir, { withFileTypes: true });
  if (source) entries.sort((a, b) => a.name.localeCompare(b.name));
  for (const entry of entries) {
    const name = prefix + entry.name;
    if (name === 'engine') continue;
    if (entry.isDirectory()) {
      if (source && SKIP_DIRS.has(entry.name)) continue;
      yield* paths(join(dir, entry.name), tree, name + '/');
    } else if (entry.isFile() || (!source && entry.isSymbolicLink())) {
      if (source && entry.name === '.DS_Store') continue;
      yield name;
    }
  }
}

/** Writes `bytes` to `file` only if content differs, preserving mtime for Cargo fingerprints. */
function writeIfChanged(file, bytes) {
  if (fs.existsSync(file) && bytes.equals(fs.readFileSync(file))) return false;
  fs.mkdirSync(dirname(file), { recursive: true });
  fs.writeFileSync(file, bytes);
  return true;
}

function linkEngine(dir, engineRoot) {
  const link = join(dir, 'engine');
  const current = fs.lstatSync(link, { throwIfNoEntry: false });
  if (current?.isSymbolicLink() && resolve(dir, fs.readlinkSync(link)) === engineRoot) return;
  if (current) fs.rmSync(link, { recursive: true });
  fs.symlinkSync(engineRoot, link);
}

/**
 * Captures a consistent snapshot of `game.dir` into the fixed-path `snapshotDir` strictly
 * outside `game/`. Unchanged source files retain their mtime so Cargo's incremental cache stays warm;
 * deleted files are removed; `engine` is kept as a symlink; and workspace-member games
 * (`!game.own`) have their standalone `Cargo.toml`, `rust-toolchain.toml`, and `Cargo.lock`
 * prepared as for a new game so both forms share one locked build path.
 */
export function captureSnapshot(game, snapshotDir, { engineCommit, env = process.env, pageFiles } = {}) {
  const t0 = performance.now();
  const srcDir = resolve(game.dir);
  const dstDir = resolve(snapshotDir);
  fs.mkdirSync(dstDir, { recursive: true });

  const files = new Map();
  for (const name of paths(srcDir, 'source')) files.set(name, fs.readFileSync(join(srcDir, name)));
  const engineRoot = fs.realpathSync(game.engine);

  if (!game.own) {
    const commit =
      engineCommit ??
      Bun.spawnSync(['git', '-C', engineRoot, 'rev-parse', 'HEAD'], { stdout: 'pipe' })
        .stdout.toString()
        .trim();
    const workspace = Bun.TOML.parse(fs.readFileSync(join(engineRoot, 'game/Cargo.toml'), 'utf8'));
    const rawManifest = files.get('Cargo.toml')?.toString('utf8');
    if (!rawManifest) {
      throw new Error(`snapshot source ${srcDir} is missing Cargo.toml`);
    }
    files.set('Cargo.toml', Buffer.from(ownManifest(rawManifest, workspace, commit), 'utf8'));
    const toolchainPath = join(engineRoot, 'rust-toolchain.toml');
    if (fs.existsSync(toolchainPath)) {
      files.set('rust-toolchain.toml', fs.readFileSync(toolchainPath));
    }
    files.delete('Cargo.lock');
  }

  linkEngine(dstDir, engineRoot);

  let filesChanged = 0;
  let filesDeleted = 0;

  for (const [rel, bytes] of files) {
    if (writeIfChanged(join(dstDir, rel), bytes)) filesChanged += 1;
  }

  for (const prev of paths(dstDir, 'snapshot')) {
    if (!files.has(prev) && (game.own || prev !== 'Cargo.lock')) {
      fs.rmSync(join(dstDir, prev), { force: true });
      filesDeleted += 1;
    }
  }

  if (!game.own) {
    // A path dependency can move without changing the workspace lock. Ask
    // Cargo which packages this standalone manifest reaches on each capture.
    const path = join(dstDir, 'Cargo.lock');
    const before = fs.existsSync(path) ? fs.readFileSync(path) : null;
    const frozen = readGame(dstDir);
    checkCargo(frozen.dir, env);
    const packages = seedLock(frozen.dir, engineRoot, env);
    const lock = fs.readFileSync(path);
    const engineLock = fs.readFileSync(join(engineRoot, 'game/Cargo.lock'), 'utf8');
    assertLock(Bun.TOML.parse(lock.toString()).package, Bun.TOML.parse(engineLock).package);
    // The member itself is the one engine package deliberately copied outside the checkout.
    sourced(frozen, packages.filter(p => p.manifest !== frozen.file));
    files.set('Cargo.lock', lock);
    if (!before?.equals(lock)) filesChanged++;
  }

  // Only exact paths in the captured tree can become HTTP responses. The
  // snapshot excludes symlinks, even when the page lists one explicitly.
  let page;
  if (pageFiles?.size) {
    page = new Map();
    for (const name of pageFiles) {
      if (!files.has(name)) throw new Error(`Missing page file ${name}. Check files in page.mjs`);
      page.set(name, files.get(name));
    }
  }
  return {
    snapshotDir: dstDir,
    manifestPath: join(dstDir, 'Cargo.toml'),
    digest: digestOf(files),
    page,
    pageDigest: page && digestOf(page),
    fileCount: files.size,
    filesChanged,
    filesDeleted,
    snapshotMs: Math.round((performance.now() - t0) * 100) / 100,
  };
}

function digestOf(files) {
  const hash = createHash('sha256');
  for (const [rel, bytes] of files) {
    hash.update(rel);
    hash.update('\0');
    hash.update(bytes);
    hash.update('\0');
  }
  return hash.digest('hex');
}

/**
 * Copies built generation outputs into an immutable `genDir` (`LLP 1183.009 O11`), keeping
 * previous generations readable for `back` rollback and post-commit `O9` witness execution.
 * `entries` is an array of `{ from, to }` where `to` is relative to `genDir`.
 */
export function copyGenerationArtifacts(entries, genDir) {
  const outDir = resolve(genDir);
  fs.mkdirSync(outDir, { recursive: true });
  const copied = [];
  for (const { from, to } of entries) {
    const dest = join(outDir, to);
    fs.mkdirSync(dirname(dest), { recursive: true });
    fs.copyFileSync(from, dest);
    copied.push(dest);
  }
  return { genDir: outDir, files: copied };
}
