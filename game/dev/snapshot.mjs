// Fixed-path frozen-input snapshots and immutable generation artifact copies
// (LLP 1183.008.007 U6, LLP 1183.009 O7/O11, LLP 1229 D4 Slice 2).
import { createHash } from 'node:crypto';
import {
  copyFileSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';
import { ownManifest, seedLock } from './new.mjs';
import { assertLock, checkCargo, readGame, sourced } from './line.mjs';

const SKIP_DIRS = new Set(['target', 'dist', 'dist-kept', 'node_modules', '.git', 'engine']);
const SKIP_FILES = new Set(['.DS_Store']);

/** Recursively collects relative file paths and raw bytes from `root` in sorted order. */
function collectTree(root, dir = root, out = new Map()) {
  const entries = readdirSync(dir, { withFileTypes: true }).sort((a, b) =>
    a.name.localeCompare(b.name),
  );
  for (const entry of entries) {
    const full = join(dir, entry.name);
    const rel = relative(root, full).split('\\').join('/');
    if (entry.isSymbolicLink()) continue;
    if (entry.isDirectory()) {
      if (SKIP_DIRS.has(entry.name)) continue;
      collectTree(root, full, out);
    } else if (entry.isFile()) {
      if (SKIP_FILES.has(entry.name)) continue;
      out.set(rel, readFileSync(full));
    }
  }
  return out;
}

/** Recursively collects relative paths currently present in `snapshotDir` (excluding `engine`). */
function existingFiles(root, dir = root, out = new Set()) {
  if (!existsSync(dir)) return out;
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, entry.name);
    const rel = relative(root, full).split('\\').join('/');
    if (rel === 'engine') continue;
    if (entry.isSymbolicLink() || entry.isFile()) {
      out.add(rel);
    } else if (entry.isDirectory()) {
      existingFiles(root, full, out);
    }
  }
  return out;
}

/** Writes `bytes` to `file` only if content differs, preserving mtime for Cargo fingerprints. */
function writeIfChanged(file, bytes) {
  if (existsSync(file)) {
    const current = readFileSync(file);
    if (Buffer.compare(current, bytes) === 0) return false;
  }
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, bytes);
  return true;
}

/** Ensures `linkPath` is a symlink pointing to `target` without touching it when already equal. */
function ensureSymlink(linkPath, target) {
  const canonical = realpathSync(target);
  try {
    const st = lstatSync(linkPath);
    if (st.isSymbolicLink() && resolve(dirname(linkPath), readlinkSync(linkPath)) === canonical) {
      return;
    }
    rmSync(linkPath, { recursive: true, force: true });
  } catch {
    // Missing symlink; create fresh.
  }
  mkdirSync(dirname(linkPath), { recursive: true });
  symlinkSync(canonical, linkPath);
}

/**
 * Captures a consistent snapshot of `game.dir` into the fixed-path `snapshotDir` strictly
 * outside `game/`. Unchanged source files retain their mtime so Cargo's incremental cache stays warm;
 * deleted files are removed; `engine` is kept as a symlink; and workspace-member games
 * (`!game.own`) have their standalone `Cargo.toml`, `rust-toolchain.toml`, and `Cargo.lock`
 * prepared as for a new game so both forms share one locked build path.
 */
export function captureSnapshot(game, snapshotDir, { engineCommit, env = process.env } = {}) {
  const t0 = performance.now();
  const srcDir = resolve(game.dir);
  const dstDir = resolve(snapshotDir);
  mkdirSync(dstDir, { recursive: true });

  const files = collectTree(srcDir);
  const engineRoot = realpathSync(game.engine);

  if (!game.own) {
    const commit =
      engineCommit ??
      Bun.spawnSync(['git', '-C', engineRoot, 'rev-parse', 'HEAD'], { stdout: 'pipe' })
        .stdout.toString()
        .trim();
    const workspace = Bun.TOML.parse(readFileSync(join(engineRoot, 'game/Cargo.toml'), 'utf8'));
    const rawManifest = files.get('Cargo.toml')?.toString('utf8');
    if (!rawManifest) {
      throw new Error(`snapshot source ${srcDir} is missing Cargo.toml`);
    }
    files.set('Cargo.toml', Buffer.from(ownManifest(rawManifest, workspace, commit), 'utf8'));
    const toolchainPath = join(engineRoot, 'rust-toolchain.toml');
    if (existsSync(toolchainPath)) {
      files.set('rust-toolchain.toml', readFileSync(toolchainPath));
    }
    files.delete('Cargo.lock');
  }

  ensureSymlink(join(dstDir, 'engine'), engineRoot);

  let filesChanged = 0;
  let filesDeleted = 0;

  for (const [rel, bytes] of files) {
    if (writeIfChanged(join(dstDir, rel), bytes)) filesChanged += 1;
  }

  for (const prev of existingFiles(dstDir)) {
    if (!files.has(prev) && (game.own || prev !== 'Cargo.lock')) {
      rmSync(join(dstDir, prev), { force: true });
      filesDeleted += 1;
    }
  }

  if (!game.own) {
    // A path dependency can move without changing the workspace lock. Ask
    // Cargo which packages this standalone manifest reaches on each capture.
    const path = join(dstDir, 'Cargo.lock');
    const before = existsSync(path) ? readFileSync(path) : null;
    const frozen = readGame(dstDir);
    checkCargo(frozen.dir, env);
    const packages = seedLock(frozen.dir, engineRoot, env);
    const lock = readFileSync(path);
    const engineLock = readFileSync(join(engineRoot, 'game/Cargo.lock'), 'utf8');
    assertLock(Bun.TOML.parse(lock.toString()).package, Bun.TOML.parse(engineLock).package);
    // The member itself is the one engine package deliberately copied outside the checkout.
    sourced(frozen, packages.filter(p => p.manifest !== frozen.file));
    files.set('Cargo.lock', lock);
    if (!before?.equals(lock)) filesChanged++;
  }

  const hash = createHash('sha256');
  for (const [rel, bytes] of files) {
    hash.update(rel);
    hash.update('\0');
    hash.update(bytes);
    hash.update('\0');
  }
  return {
    snapshotDir: dstDir,
    manifestPath: join(dstDir, 'Cargo.toml'),
    digest: hash.digest('hex'),
    fileCount: files.size,
    filesChanged,
    filesDeleted,
    snapshotMs: Math.round((performance.now() - t0) * 100) / 100,
  };
}

/**
 * Copies built generation outputs into an immutable `genDir` (`LLP 1183.009 O11`), keeping
 * previous generations readable for `back` rollback and post-commit `O9` witness execution.
 * `entries` is an array of `{ from, to }` where `to` is relative to `genDir`.
 */
export function copyGenerationArtifacts(entries, genDir) {
  const outDir = resolve(genDir);
  mkdirSync(outDir, { recursive: true });
  const copied = [];
  for (const { from, to } of entries) {
    const dest = join(outDir, to);
    mkdirSync(dirname(dest), { recursive: true });
    copyFileSync(from, dest);
    copied.push(dest);
  }
  return { genDir: outDir, files: copied };
}
