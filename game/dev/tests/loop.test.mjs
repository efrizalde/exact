import { afterEach, describe, expect, test } from 'bun:test';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { cargoArtifact } from '../../scripts/artifact.mjs';
import {
  createLoopController,
  createWebBuildLoop,
  dev,
  loadPageShellOptions,
  parseDevArgs,
  spawnNativeInstance,
  startWebReloadServer,
} from '../loop.mjs';
import { devCacheRoot } from '../build-cache.mjs';
import { readGame } from '../line.mjs';
import { scaffold } from '../new.mjs';
import { copyGenerationArtifacts } from '../snapshot.mjs';
import * as shell from '../web-shell.mjs';
import { apart, copiedLock } from './games.mjs';

const ENGINE = resolve(import.meta.dir, '../../..');
const temps = [];
const makeTemp = prefix => {
  const dir = mkdtempSync(join(tmpdir(), prefix));
  temps.push(dir);
  return dir;
};

afterEach(() => {
  while (temps.length) rmSync(temps.pop(), { recursive: true, force: true });
});

/** Deterministic in-memory O14 instance double for testing every reload law & failure mode. */
function makeDoubleFactory(behaviors) {
  let spawned = 0;
  return async genInfo => {
    const id = ++spawned;
    const cfg = behaviors(genInfo, id) ?? {};
    let state = { tick: cfg.startTick ?? 0, hash: cfg.startHash ?? `h-${genInfo.gen}`, held: false };
    let ended = false;
    return {
      async call(op, payload = {}) {
        if (ended) throw new Error('ended');
        if (cfg.failAt === op) throw new Error(cfg.failMessage ?? `seeded failure at ${op}`);
        if (cfg.delayAt === op) await Bun.sleep(cfg.delayMs ?? 50);
        if (op === 'warm') return { ok: true, op, surface: Boolean(payload.surface) };
        if (op === 'start') {
          state = { tick: 0, hash: cfg.startHash ?? `start-${genInfo.gen}`, held: false };
          return { ok: true, op, tick: 0, hash: state.hash };
        }
        if (op === 'hold') {
          state.held = true;
          return { ok: true, op, tick: state.tick, hash: state.hash };
        }
        if (op === 'carry') {
          return {
            ok: true,
            op,
            tick: state.tick,
            hash: state.hash,
            save_hex: `53415645${String(state.tick).padStart(4, '0')}`,
            held: '0:left',
          };
        }
        if (op === 'adopt') {
          const outcome = cfg.outcome ?? 'continued';
          const paused = Boolean(cfg.paused);
          state = {
            tick: outcome === 'restarted' ? 0 : cfg.adoptTick ?? 10,
            hash: cfg.adoptHash ?? `adopted-${genInfo.gen}`,
            held: true,
          };
          return {
            ok: true,
            op,
            outcome,
            refusal: outcome === 'restarted' ? (cfg.refusal ?? 'identity mismatch') : null,
            tick: state.tick,
            hash: state.hash,
            paused,
            ticks_run: paused ? 0 : 1,
            fork_hash: cfg.forkHash ?? `fork-${genInfo.gen}`,
          };
        }
        if (op === 'draw') return { ok: true, op, drawn: true, frame_bytes: 128 };
        if (op === 'show') {
          state.held = false;
          return { ok: true, op, tick: state.tick, hash: state.hash };
        }
        if (op === 'resume') {
          state.held = false;
          return { ok: true, op, tick: state.tick, hash: state.hash };
        }
        if (op === 'forked') return { ok: true, op, save_hex: `464f524b${genInfo.gen}` };
        if (op === 'step') {
          state.tick += payload.ticks ?? 1;
          return { ok: true, op, tick: state.tick, hash: state.hash };
        }
        if (op === 'end') {
          ended = true;
          return { ok: true, op };
        }
        throw new Error(`unexpected op ${op}`);
      },
      async end() {
        ended = true;
      },
      kill() {
        ended = true;
      },
    };
  };
}

function makeFakeGame() {
  const dir = makeTemp('exact-loop-game-');
  mkdirSync(join(dir, 'src'), { recursive: true });
  writeFileSync(join(dir, 'Cargo.toml'), '[package]\nname = "fake-game"\n');
  writeFileSync(join(dir, 'src/lib.rs'), 'pub fn tick() -> u32 { 1 }\n');
  return { dir, own: true, engine: ENGINE, name: 'fake-game' };
}

describe('Slice 4 resident game dev loop (LLP 1183.009 & LLP 1229)', () => {
  test('parseDevArgs accepts valid flags and refuses unknown options', () => {
    expect(parseDevArgs([])).toEqual({ window: false, port: 8000, once: false });
    expect(parseDevArgs(['--window', '--port', '9012', '--once'])).toEqual({
      window: true,
      port: 9012,
      once: true,
    });
    expect(() => parseDevArgs(['--bogus'])).toThrow(/game dev has no option "--bogus"/);
  });

  test('continued reload runs O9 post-commit witness (same and differing fork hashes) + back/restart', async () => {
    const game = makeFakeGame();
    const cacheRoot = makeTemp('exact-loop-cache-');
    const forkByGen = { 1: 'aaaa', 2: 'aaaa', 3: 'bbbb' };
    const loop = createLoopController({
      game,
      cacheRoot,
      build: async ({ genDir }) => {
        const artifact = join(genDir, 'game.bin');
        writeFileSync(artifact, 'bin');
        return { ok: true, compileMs: 5, artifact };
      },
      spawnInstance: makeDoubleFactory(genInfo => ({
        forkHash: forkByGen[genInfo.gen] ?? 'cccc',
      })),
    });

    const first = await loop.start();
    expect(first.ok).toBe(true);
    expect(first.outcome).toBe('started');
    expect(loop.active.gen).toBe(1);

    // Gen 2: identical 1-tick fork hash -> witness reports "no difference in one tick".
    const r2 = await loop.notifyChange();
    expect(r2.ok).toBe(true);
    expect(r2.outcome).toBe('continued');
    const w2 = loop.records.find(r => r.type === 'witness' && r.tx === r2.tx);
    expect(w2?.status).toBe('no difference in one tick');

    // Gen 3: differing 1-tick fork hash -> witness reports "difference in one tick" with lazy saves.
    const r3 = await loop.notifyChange();
    expect(r3.ok).toBe(true);
    const w3 = loop.records.find(r => r.type === 'witness' && r.tx === r3.tx);
    expect(w3?.status).toBe('difference in one tick');
    expect(w3?.hasSaves).toBe(true);

    // Delete source file, then `back` still restores kept gen 2 from its immutable directory (O11).
    rmSync(join(game.dir, 'src/lib.rs'));
    const rolled = await loop.back();
    expect(rolled.ok).toBe(true);
    expect(rolled.outcome).toBe('rolled-back');
    expect(loop.active.gen).toBe(2);

    // `restart` starts a fresh world at tick 0 (O15).
    const restarted = await loop.restart();
    expect(restarted.ok).toBe(true);
    expect(restarted.outcome).toBe('restarted');
    expect(restarted.tick).toBe(0);

    await loop.close();
  });

  test('build, warm, adopt, hold-budget, and determinism failures abandon candidate and keep active world (Law 5)', async () => {
    const game = makeFakeGame();
    const cacheRoot = makeTemp('exact-loop-fail-');
    let failBuild = false;
    let mode = 'ok';

    const loop = createLoopController({
      game,
      cacheRoot,
      holdBudgetMs: 60,
      build: async ({ genDir }) => {
        if (failBuild) return { ok: false, message: 'compile error E0308' };
        const artifact = join(genDir, 'game.bin');
        writeFileSync(artifact, 'bin');
        return { ok: true, compileMs: 2, artifact };
      },
      spawnInstance: makeDoubleFactory(genInfo => {
        if (genInfo.gen === 1) return {};
        if (mode === 'warm-fail') return { failAt: 'warm', failMessage: 'gpu unavailable' };
        if (mode === 'adopt-panic') return { failAt: 'adopt', failMessage: 'panicked in adopt' };
        if (mode === 'hold-slow') return { delayAt: 'draw', delayMs: 90 };
        return {};
      }),
    });

    await loop.start();
    const gen1 = loop.active;

    // 1. Determinism refusal before build.
    writeFileSync(join(game.dir, 'src/lib.rs'), 'pub fn bad() { let _ = std::time::Instant::now(); }\n');
    const det = await loop.notifyChange();
    expect(det.ok).toBe(false);
    expect(det.stage).toBe('determinism');
    expect(loop.active).toBe(gen1);
    writeFileSync(join(game.dir, 'src/lib.rs'), 'pub fn ok() -> u32 { 2 }\n');

    // 2. Compile failure.
    failBuild = true;
    const bFail = await loop.notifyChange();
    expect(bFail.ok).toBe(false);
    expect(bFail.stage).toBe('build');
    expect(loop.active).toBe(gen1);
    failBuild = false;

    // 3. Warm failure.
    mode = 'warm-fail';
    const wFail = await loop.notifyChange();
    expect(wFail.ok).toBe(false);
    expect(wFail.stage).toBe('warm');
    expect(loop.active).toBe(gen1);

    // 4. Adopt panic.
    mode = 'adopt-panic';
    const aFail = await loop.notifyChange();
    expect(aFail.ok).toBe(false);
    expect(aFail.stage).toBe('hold');
    expect(loop.active).toBe(gen1);

    // 5. Blown hold budget -> abandoned and old instance resumed.
    mode = 'hold-slow';
    const hFail = await loop.notifyChange();
    expect(hFail.ok).toBe(false);
    expect(hFail.stage).toBe('hold');
    expect(loop.active).toBe(gen1);

    await loop.close();
  });

  test('three edits arriving mid-build supersede the stale build and commit only the newest edit (Law 7)', async () => {
    const game = makeFakeGame();
    const cacheRoot = makeTemp('exact-loop-sup-');
    let releaseFirst;
    let buildNum = 0;
    const seenDigests = [];

    const loop = createLoopController({
      game,
      cacheRoot,
      build: async ({ genDir, snap }) => {
        buildNum += 1;
        seenDigests.push(snap.digest);
        if (buildNum === 2) {
          await new Promise(r => {
            releaseFirst = r;
          });
        }
        const artifact = join(genDir, 'game.bin');
        writeFileSync(artifact, snap.digest);
        return { ok: true, compileMs: 1, artifact };
      },
      spawnInstance: makeDoubleFactory(() => ({})),
    });

    await loop.start();
    writeFileSync(join(game.dir, 'src/lib.rs'), 'pub fn tick() -> u32 { 10 }\n');
    const firstReload = loop.notifyChange();
    await Bun.sleep(10);

    // Three edits arrive while build #2 is still in flight.
    writeFileSync(join(game.dir, 'src/lib.rs'), 'pub fn tick() -> u32 { 20 }\n');
    await loop.notifyChange();
    writeFileSync(join(game.dir, 'src/lib.rs'), 'pub fn tick() -> u32 { 30 }\n');
    await loop.notifyChange();
    writeFileSync(join(game.dir, 'src/lib.rs'), 'pub fn tick() -> u32 { 40 }\n');
    await loop.notifyChange();

    releaseFirst();
    const finalRec = await firstReload;
    expect(finalRec.ok).toBe(true);
    // Build #2 was marked superseded; build #3 compiled the final edit (40).
    expect(loop.records.some(r => r.outcome === 'superseded')).toBe(true);
    expect(buildNum).toBe(3);

    await loop.close();
  });

  test('quiet loop starts zero builds and takes zero snapshots when no file changes (Law 10)', async () => {
    const game = makeFakeGame();
    const cacheRoot = makeTemp('exact-loop-quiet-');
    const loop = createLoopController({
      game,
      cacheRoot,
      build: async ({ genDir }) => {
        const artifact = join(genDir, 'game.bin');
        writeFileSync(artifact, 'bin');
        return { ok: true, compileMs: 1, artifact };
      },
      spawnInstance: makeDoubleFactory(() => ({})),
    });

    await loop.start();
    const before = { ...loop.stats };
    loop.startWatching();
    await Bun.sleep(80);
    expect(loop.stats.buildsStarted).toBe(before.buildsStarted);
    expect(loop.stats.snapshotsTaken).toBe(before.snapshotsTaken);
    await loop.close();
  });

  test('reload keeps the page bootstrap and substitutes the development host at its import', async () => {
    const game = makeFakeGame();
    const author = `<canvas></canvas>
<script type="module">window.before = true;</script>
<script type="module">
import {open} from './host.mjs';
window.game = open(document.querySelector('canvas')).then(game => {
  document.title = 'Ready';
  return game;
});
</script>`;
    mkdirSync(join(game.dir, 'web'), { recursive: true });
    writeFileSync(join(game.dir, 'web/index.html'), author);
    const server = startWebReloadServer({ game, cacheRoot: makeTemp('exact-loop-input-') });
    try {
      const html = await (await fetch(server.url)).text();
      expect(html).toContain(author);
      const host = await fetch(server.url + '/host.mjs');
      expect(host.status).toBe(200);
      expect(host.headers.get('content-type')).toContain('text/javascript');
      const source = await host.text();
      expect(source).toContain('/dev/web-shell.mjs');
      expect(source).not.toContain('transferControlToOffscreen');
    } finally {
      server.stop();
    }
  });

  test('reload and delivery serve only declared page files at their import URLs', async () => {
    const { serve } = await import('../../web/build.mjs');
    const game = makeFakeGame();
    const cacheRoot = makeTemp('exact-loop-files-');
    const dist = join(cacheRoot, 'dist');
    const files = [
      ['web/theme.css', 'text/css', 'canvas { background: gold }'],
      ['web/app.mjs', 'text/javascript', "import './extra.js';"],
      ['web/extra.js', 'text/javascript', 'window.loaded = 1;'],
    ];
    const names = files.map(([name]) => name);
    writeFileSync(join(game.dir, 'page.mjs'), `export default { files: ${JSON.stringify(names)} };`);
    for (const dir of [game.dir, dist]) {
      mkdirSync(join(dir, 'web'), { recursive: true });
      for (const [name, , body] of files) writeFileSync(join(dir, name), body);
    }
    writeFileSync(join(game.dir, 'web/private.js'), 'not declared');
    const server = startWebReloadServer({ game, cacheRoot, ...await loadPageShellOptions(game.dir) });
    const page = serve(0, dist);
    const loop = createWebBuildLoop({
      game, cacheRoot, webServer: server,
      compileWasm: async ({ snapshotDir }) => ({ ok: true, artifactPath: join(snapshotDir, 'src/lib.rs') }),
      generateSchema: async () => ({ ok: true, schemaSource: 'export {};' }),
    });
    try {
      const first = await loop.trigger();
      for (const base of [server.url, page.url]) {
        for (const [name, type, body] of files) {
          const response = await fetch(new URL(name, base));
          expect([name, response.status, response.headers.get('content-type'), await response.text()])
            .toEqual([name, 200, type, body]);
        }
        expect((await fetch(new URL('web/private.js', base))).status).toBe(404);
      }
      const extra = new URL('./extra.js', new URL('web/app.mjs', server.url));
      rmSync(join(game.dir, 'web/extra.js'));
      symlinkSync('private.js', join(game.dir, 'web/extra.js'));
      const failed = await loop.trigger();
      expect(failed.message).toContain('web/extra.js');
      expect(await (await fetch(extra)).text()).toBe('window.loaded = 1;');
      rmSync(join(game.dir, 'web/extra.js'));
      writeFileSync(join(game.dir, 'web/extra.js'), 'window.loaded = 2;');
      const edit = await loop.trigger();
      expect(edit.gen).toBe(first.gen + 1);
      expect(edit.pageDigest).not.toBe(first.pageDigest);
      expect(await (await fetch(extra)).text()).toBe('window.loaded = 2;');
      writeFileSync(join(game.dir, 'src/lib.rs'), 'pub fn tick() {}');
      expect((await loop.trigger()).pageDigest).toBe(edit.pageDigest);
    } finally {
      server.stop();
      page.stop(true);
    }
  });

  test('web reload server serves shell, worker, generation wasm, SSE stream, and /tune/ coexistence', async () => {
    const game = makeFakeGame();
    const cacheRoot = makeTemp('exact-loop-web-');
    const genDir = join(cacheRoot, 'gen/1');
    mkdirSync(genDir, { recursive: true });
    writeFileSync(join(genDir, 'fixture.wasm'), Buffer.from([0x00, 0x61, 0x73, 0x6d]));

    const server = startWebReloadServer({
      game,
      cacheRoot,
      port: 0,
      tuneHandler: req =>
        new URL(req.url).pathname === '/tune/status'
          ? Response.json({ ok: true, revision: 1 })
          : null,
    });
    try {
      const html = await (await fetch(`${server.url}/`)).text();
      expect(html).toContain('./host.mjs');
      for (const path of ['web-shell', 'web-worker', 'wire', 'ring/ring', 'ring/command-reader', 'ring/reply-schema', 'ring/shared/replies']) {
        const response = await fetch(`${server.url}/dev/${path}.mjs`);
        expect(response.status).toBe(200);
        expect(response.headers.get('content-type')).toContain('text/javascript');
        expect((await response.text()).length).toBeGreaterThan(0);
      }
      const wasmRes = await fetch(`${server.url}/gen/1/fixture.wasm`);
      expect(wasmRes.status).toBe(200);
      expect(wasmRes.headers.get('content-type')).toBe('application/wasm');
      const tuneRes = await (await fetch(`${server.url}/tune/status`)).json();
      expect(tuneRes).toEqual({ ok: true, revision: 1 });

      async function reconnect(lastId, count = 1, onOpen) {
        const stream = await fetch(`${server.url}/dev/reload/stream`, {
          headers: lastId ? { 'Last-Event-ID': lastId } : {},
          signal: AbortSignal.timeout(5_000),
        });
        onOpen?.();
        let text = '';
        for await (const chunk of stream.body.pipeThrough(new TextDecoderStream())) {
          text += chunk;
          if (text.split('\n\n').length > count) return text.split('\n\n').slice(0, count);
        }
        throw new Error('reload stream ended before an event');
      }
      server.broadcast('diagnostic', { message: 'initial build failed' });
      expect((await reconnect())[0]).toContain('initial build failed');
      server.broadcast('generation', { gen: 1 });
      const [first] = await reconnect();
      expect(first).toContain('event: generation');
      const id = first.match(/^id: (.+)$/m)?.[1];
      expect(id).toBeTruthy();
      // Receipt can precede a failed Wasm fetch. Only the shell knows whether a swap succeeded.
      expect(await reconnect(id)).toEqual([first]);
      expect(await reconnect(id, 2, () => server.broadcast('retry'))).toEqual([first, first]);
      server.broadcast('diagnostic', { message: 'src/lib.rs:1: expected item' });
      const [replayed, diagnostic] = await reconnect(id, 2);
      expect(replayed).toBe(first);
      expect(diagnostic).toContain('event: diagnostic');
      expect(diagnostic).toContain('src/lib.rs:1');
      server.broadcast('generation', { gen: 2 });
      const [next] = await reconnect(id);
      expect(next).toContain('data: {"gen":2}');
      expect(next).not.toContain(id);
    } finally {
      server.stop();
    }
  });

  test('a reconnect retries a failed worker load, skipping only successful swaps in queue order', async () => {
    const enqueue = shell.createReloadQueue();
    const swaps = [];
    const apply = async id => {
      swaps.push(id);
      if (swaps.length === 1) return { ok: false, stage: 'warm', error: 'Wasm fetch disconnected' };
      return { ok: true };
    };
    const send = id => enqueue(() => apply(id), id);
    await Promise.all([send('a'), send('a'), send('a'), send('b'), send('b')]);
    expect(swaps).toEqual(['a', 'a', 'b']);
    const back = await enqueue(() => ({ ok: true, gen: 'a' }));
    expect(back.gen).toBe('a');
    await send('b');
    expect(swaps).toEqual(['a', 'a', 'b']);
  });

  test('compactHoldQueue drops key pressed and released during hold (O12 Law 6)', () => {
    const down = { kind: { name: 'Pressed', 0: 'left' }, at: 1 };
    const right = { kind: { name: 'Pressed', 0: 'right' }, at: 2 };
    const pointer = { kind: { name: 'Pointer', 0: { phase: { name: 'Up' } } }, at: 3 };
    const up = { kind: { name: 'Released', 0: 'left' }, at: 4 };
    expect(shell.compactHoldQueue([down, right, pointer, up])).toEqual([right, pointer]);
    expect(shell.compactHoldQueue([up, down])).toEqual([up, down]);
  });

  test('timed-out JSONL call discards its late reply so the next call and recovery resume receive their own reply', async () => {
    const dir = makeTemp('exact-loop-timeout-');
    const logFile = join(dir, 'ops.log');
    const stubBin = join(dir, 'delayed-o14.sh');
    const stubScript = join(dir, 'delayed-o14.mjs');
    writeFileSync(
      stubScript,
      `import { appendFileSync } from 'node:fs';
const logPath = process.env.STUB_LOG;
const delayOp = process.env.DELAY_OP ?? '';
const delayMs = Number(process.env.DELAY_MS ?? '0');
let buf = '';
for await (const chunk of Bun.stdin.stream()) {
  buf += new TextDecoder().decode(chunk);
  let nl;
  while ((nl = buf.indexOf('\\n')) >= 0) {
    const line = buf.slice(0, nl).trim();
    buf = buf.slice(nl + 1);
    if (!line) continue;
    const req = JSON.parse(line);
    if (logPath) appendFileSync(logPath, req.op + '\\n');
    if (req.op === delayOp && delayMs > 0) await Bun.sleep(delayMs);
    if (req.op === 'warm') process.stdout.write(JSON.stringify({ ok: true, op: 'warm', surface: false }) + '\\n');
    else if (req.op === 'start') process.stdout.write(JSON.stringify({ ok: true, op: 'start', tick: 0, hash: 'h0' }) + '\\n');
    else if (req.op === 'hold') process.stdout.write(JSON.stringify({ ok: true, op: 'hold', tick: 7, hash: 'h7', seq: 1 }) + '\\n');
    else if (req.op === 'resume') process.stdout.write(JSON.stringify({ ok: true, op: 'resume', tick: 7, hash: 'h7', seq: 2 }) + '\\n');
    else if (req.op === 'end') {
      process.stdout.write(JSON.stringify({ ok: true, op: 'end' }) + '\\n');
      process.exit(0);
    } else {
      process.stdout.write(JSON.stringify({ ok: true, op: req.op, tag: req.tag ?? req.op }) + '\\n');
    }
  }
}
`,
    );
    writeFileSync(stubBin, `#!/bin/sh\nexec "${process.execPath}" "${stubScript}" "$@"\n`);
    chmodSync(stubBin, 0o755);

    // 1. Direct JSONL client check: delayed `old` times out; immediate `new` must receive `new`, not `old`.
    const direct = spawnNativeInstance(stubBin, {
      env: { ...process.env, DELAY_OP: 'old', DELAY_MS: '120' },
    });
    try {
      await expect(direct.call('old', { tag: 'first' }, { timeoutMs: 30 })).rejects.toThrow(/timed out/);
      const reply = await direct.call('new', { tag: 'second' }, { timeoutMs: 1_000 });
      expect(reply.op).toBe('new');
      expect(reply.tag).toBe('second');
    } finally {
      await direct.end();
    }

    // 2. Actual reload recovery sequence: `hold` times out on old instance, recovery sends `resume`,
    //    and `resume` must wait for `resume`'s own reply (not resolve early on `hold`'s late reply).
    const game = makeFakeGame();
    const cacheRoot = makeTemp('exact-loop-timeout-recovery-');
    const seenReplies = [];
    const loop = createLoopController({
      game,
      cacheRoot,
      holdBudgetMs: 40,
      build: async ({ genDir }) => {
        const artifact = join(genDir, 'game.bin');
        writeFileSync(artifact, 'bin');
        return { ok: true, compileMs: 1, artifact };
      },
      spawnInstance: ({ gen }) => {
        const inst = spawnNativeInstance(stubBin, {
          env: {
            ...process.env,
            STUB_LOG: gen === 1 ? logFile : '',
            DELAY_OP: gen === 1 ? 'hold' : '',
            DELAY_MS: gen === 1 ? '70' : '0',
          },
        });
        if (gen !== 1) return inst;
        return {
          ...inst,
          async call(op, payload, opts) {
            // Give recovery `resume` ample time to finish after the delayed `hold` completes.
            const effOpts = op === 'resume' ? { ...opts, timeoutMs: 1_000 } : opts;
            const res = await inst.call(op, payload, effOpts);
            seenReplies.push({ op, replyOp: res.op, seq: res.seq });
            return res;
          },
        };
      },
    });
    try {
      const started = await loop.start();
      expect(started.ok).toBe(true);
      const abandoned = await loop.notifyChange();
      expect(abandoned.ok).toBe(false);
      expect(abandoned.outcome).toBe('abandoned');
      expect(abandoned.stage).toBe('hold');
      expect(abandoned.message).toContain('timed out');
      expect(seenReplies.find(r => r.op === 'resume')).toEqual({ op: 'resume', replyOp: 'resume', seq: 2 });
      const ping = await loop.active.instance.call('ping', { tag: 'after-recovery' }, { timeoutMs: 1_000 });
      expect(ping.op).toBe('ping');
      expect(ping.tag).toBe('after-recovery');
      expect(readFileSync(logFile, 'utf8').trim().split('\n')).toEqual(['warm', 'start', 'hold', 'resume', 'ping']);
    } finally {
      await loop.close();
    }
  });

  test('real compiled Rust game (`exact-game-starter-2d`) runs end-to-end live O14 reload, witness, restart, and back', async () => {
    // Build or reuse warmed `exact-game-starter-2d` via Cargo's artifact locator (works with any CARGO_TARGET_DIR).
    const binPath = await cargoArtifact(
      ['build', '--manifest-path', join(ENGINE, 'game/Cargo.toml'), '-p', 'exact-game-starter-2d', '--quiet'],
      { name: 'exact-game-starter-2d', kind: 'bin', executable: true },
      { cwd: ENGINE },
    );
    expect(existsSync(binPath)).toBe(true);

    const cacheRoot = makeTemp('exact-real-reload-');
    const game = { dir: join(ENGINE, 'game/starter/2d'), own: false, engine: ENGINE, name: 'exact-game-starter-2d' };
    const loop = createLoopController({
      game,
      cacheRoot,
      determinismCheck: false,
      build: async ({ genDir }) => {
        const copied = copyGenerationArtifacts([{ from: binPath, to: 'exact-game-starter-2d' }], genDir);
        return { ok: true, compileMs: 1, artifact: copied.files[0] };
      },
      spawnInstance: ({ artifact }) => spawnNativeInstance(artifact),
    });

    const s1 = await loop.start();
    expect(s1.ok).toBe(true);
    expect(s1.tick).toBe(0);

    // Advance real Rust simulation with input before reloading.
    await loop.active.instance.call('input', { action: 'right', pressed: true });
    const stepped = await loop.active.instance.call('step', { ticks: 5 });
    expect(stepped.tick).toBe(5);

    // Live O8/O14 reload into generation 2 carrying tick 5 + held "right" action + O9 witness!
    const r2 = await loop.notifyChange();
    expect(r2.ok).toBe(true);
    expect(r2.outcome).toBe('continued');
    expect(r2.tick).toBe(5);
    expect(r2.hash).toBe(stepped.hash);
    const witness = loop.records.find(r => r.type === 'witness' && r.tx === r2.tx);
    expect(witness?.status).toBe('no difference in one tick');

    // Step generation 2 further, then `back` to generation 1 at tick 5!
    const stepped2 = await loop.active.instance.call('step', { ticks: 3 });
    expect(stepped2.tick).toBe(8);
    const rolled = await loop.back();
    expect(rolled.ok).toBe(true);
    expect(rolled.tick).toBe(5);
    expect(rolled.hash).toBe(stepped.hash);

    // `restart` resets cleanly to tick 0.
    const fresh = await loop.restart();
    expect(fresh.ok).toBe(true);
    expect(fresh.tick).toBe(0);

    await loop.close();
  }, 60_000);

  test('web dev build loop writes /gen/<id>/schema.mjs, serializes builds, and loads page.mjs keyMap/defaultArgs', async () => {
    const game = makeFakeGame();
    writeFileSync(
      join(game.dir, 'page.mjs'),
      `export default {
  name: 'fake-game',
  keys: { ArrowLeft: 'left', ArrowRight: 'right' },
  start: opts => ({ stride: opts.stride ?? 7 }),
};\n`,
    );
    const cacheRoot = makeTemp('exact-web-dev-loop-');
    const shellOpts = await loadPageShellOptions(game.dir);
    expect(shellOpts).toEqual({
      keyMap: { ArrowLeft: 'left', ArrowRight: 'right' },
      defaultArgs: { stride: 7 },
    });

    const server = startWebReloadServer({
      game,
      cacheRoot,
      port: 0,
      ...shellOpts,
    });
    const broadcasts = [];
    const origBroadcast = server.broadcast;
    server.broadcast = (name, payload) => {
      broadcasts.push({ name, payload });
      origBroadcast(name, payload);
    };

    let activeBuilds = 0;
    let maxConcurrentBuilds = 0;
    const compiled = [];
    const schemas = [];
    const started = Promise.withResolvers();
    const release = Promise.withResolvers();
    const source = dir => readFileSync(join(dir, 'src/lib.rs'), 'utf8');
    const original = source(game.dir);
    const newest = original.replace('1', '3');
    const buildLoop = createWebBuildLoop({
      game,
      cacheRoot,
      engineCommit: '0'.repeat(40),
      webServer: server,
      compileWasm: async ({ snapshotDir }) => {
        activeBuilds += 1;
        maxConcurrentBuilds = Math.max(maxConcurrentBuilds, activeBuilds);
        if (!compiled.length) {
          started.resolve();
          await release.promise;
        }
        compiled.push(source(snapshotDir));
        const out = join(cacheRoot, 'built.wasm');
        writeFileSync(out, source(snapshotDir));
        activeBuilds -= 1;
        return { ok: true, compileMs: 2, artifactPath: out };
      },
      generateSchema: async ({ snapshotDir }) => {
        schemas.push(source(snapshotDir));
        return { ok: true, schemaMs: 1, schemaSource: 'export const argumentsShape = {};\n' };
      },
    });

    try {
      const p1 = buildLoop.trigger();
      await started.promise;
      writeFileSync(join(game.dir, 'src/lib.rs'), original.replace('1', '2'));
      const p2 = buildLoop.trigger();
      writeFileSync(join(game.dir, 'src/lib.rs'), newest);
      const p3 = buildLoop.trigger();
      expect(p2).toBe(p1);
      expect(p3).toBe(p1);
      release.resolve();
      const result = await p1;

      expect(maxConcurrentBuilds).toBe(1);
      expect(compiled).toEqual([original, newest]);
      expect(broadcasts.map(b => b.payload.gen)).toEqual([1]);
      expect(broadcasts[0].payload.digest).toMatch(/^[0-9a-f]{64}$/);
      expect(schemas).toEqual([newest]);
      expect(result.gen).toBe(1);
      // A duplicate file notification after publication needs no compile or second swap.
      expect(await buildLoop.trigger()).toEqual(result);
      expect(compiled).toHaveLength(2);
      expect(broadcasts.map(b => b.name)).toEqual(['generation', 'retry']);

      const wasmRes = await fetch(`${server.url}/gen/1/fixture.wasm`);
      expect(wasmRes.status).toBe(200);
      expect(await wasmRes.text()).toBe(newest);
      const schemaRes = await fetch(`${server.url}/gen/1/schema.mjs`);
      expect(schemaRes.status).toBe(200);
      expect(await schemaRes.text()).toContain('export const argumentsShape');

      const host = await (await fetch(`${server.url}/host.mjs`)).text();
      expect(host).toContain('"ArrowLeft":"left"');
      expect(host).toContain('"stride":7');
    } finally {
      server.stop();
    }
  });

  test('web edits share the job budget and keep the snapshot until both readers finish', async () => {
    const game = makeFakeGame();
    const cacheRoot = makeTemp('exact-web-pair-');
    const artifactPath = join(cacheRoot, 'output.wasm');
    const source = join(game.dir, 'src/lib.rs');
    writeFileSync(join(game.dir, 'Cargo.lock'), '');
    const calls = [];
    const schemas = [];
    const read = dir => readFileSync(join(dir, 'src/lib.rs'), 'utf8');
    const loop = createWebBuildLoop({
      game,
      cacheRoot,
      env: { CARGO_BUILD_JOBS: '3' },
      webServer: { broadcast() {} },
      compileWasm: async ({ snapshotDir, env }) => {
        calls.push(['wasm', env.CARGO_BUILD_JOBS]);
        if (read(snapshotDir) === 'broken') throw new Error('bad edit');
        writeFileSync(artifactPath, read(snapshotDir));
        return { ok: true, artifactPath };
      },
      compileSchema: async ({ snapshotDir, env }) => {
        calls.push(['schema', env.CARGO_BUILD_JOBS]);
        if (read(snapshotDir) === 'broken') {
          writeFileSync(source, 'fixed');
          loop.trigger();
          // Let the rejected compile settle before this reader uses its snapshot.
          await new Promise(resolve => setImmediate(resolve));
        }
        schemas.push(read(snapshotDir));
        return { ok: true };
      },
      generateSchema: async ({ snapshotDir }) => {
        const schemaSource = read(snapshotDir);
        calls.push(['run', schemaSource]);
        return { ok: true, schemaSource };
      },
    });
    writeFileSync(source, 'first');
    await loop.trigger();
    writeFileSync(source, 'broken');
    expect((await loop.trigger()).gen).toBe(2);
    expect(schemas).toEqual(['broken', 'fixed']);
    expect(calls).toEqual([
      ['wasm', '3'], ['run', 'first'],
      ['wasm', '2'], ['schema', '1'],
      ['wasm', '2'], ['schema', '1'], ['run', 'fixed'],
    ]);
  });

  test('web dev keeps the last good generation on failure and drains edits made during schema generation', async () => {
    const game = makeFakeGame();
    const cacheRoot = makeTemp('exact-web-recovery-');
    const artifactPath = join(cacheRoot, 'output.wasm');
    const broadcasts = [];
    const compiled = [];
    const save = source => {
      writeFileSync(join(game.dir, 'src/lib.rs'), source);
      return loop.trigger();
    };
    const start = () => createWebBuildLoop({
      game,
      cacheRoot,
      webServer: { broadcast: (name, payload) => broadcasts.push({ name, payload }) },
      compileWasm: async ({ snapshotDir }) => {
        const source = readFileSync(join(snapshotDir, 'src/lib.rs'), 'utf8');
        compiled.push(source);
        if (source === 'broken') return { ok: false, compileMs: 23, stderr: 'src/lib.rs:1: expected item' };
        writeFileSync(artifactPath, source);
        return { ok: true, artifactPath };
      },
      generateSchema: async () => {
        const source = readFileSync(artifactPath, 'utf8');
        if (source === 'bad schema') throw new Error('examples/schema.rs:3: missing shape');
        if (source === 'invalid') return { ok: false, schemaMs: 7, stderr: 'invalid schema' };
        if (source === 'revert') {
          save('original');
          throw new Error('superseded schema error');
        }
        if (source === 'stale') save('newest');
        return { ok: true, schemaSource: source };
      },
    });

    const loop = start();
    const first = await save('original');
    expect(await save('revert')).toEqual(first);
    const failed = await save('broken');
    expect(failed.stage).toBe('build');
    expect(failed.compileMs).toBe(23);
    expect(failed.message).toContain('23 ms');
    expect(failed.message).toContain('src/lib.rs:1');
    expect(failed.message).toContain('fix:');
    const refused = await save('bad schema');
    expect(refused.stage).toBe('schema');
    expect(refused.message).toContain('examples/schema.rs:3');
    expect(refused.schemaMs).toBeGreaterThanOrEqual(0);
    expect(broadcasts.map(b => b.name)).toEqual(['generation', 'retry', 'diagnostic', 'diagnostic']);
    expect(broadcasts.at(-1).payload.message).toBe(refused.message);
    expect(existsSync(join(cacheRoot, 'gen/2'))).toBe(false);

    const recovered = await save('stale');
    expect(recovered.gen).toBe(2);
    expect(broadcasts.filter(b => b.name === 'generation').map(b => b.payload.gen)).toEqual([1, 2]);
    for (const file of ['fixture.wasm', 'schema.mjs']) {
      expect(readFileSync(join(cacheRoot, 'gen/1', file), 'utf8')).toBe('original');
      expect(readFileSync(join(cacheRoot, 'gen/2', file), 'utf8')).toBe('newest');
    }
    const invalid = await save('invalid');
    expect(invalid.schemaMs).toBe(7);
    expect(invalid.message).toContain('7 ms');
    const attempts = compiled.length;
    expect(await save('newest')).toEqual(recovered);
    expect(compiled).toHaveLength(attempts);
    expect(broadcasts.at(-1)).toEqual({ name: 'diagnostic', payload: { message: null } });
    expect(broadcasts.filter(b => b.name === 'generation')).toHaveLength(2);

    // A tab can reconnect after restarting the server and still need its original rollback URLs.
    const restart = await start().trigger();
    expect(restart.gen).toBe(3);
    expect(restart.digest).toBe(recovered.digest);
    expect(readFileSync(join(cacheRoot, first.wasmUrl), 'utf8')).toBe('original');
    expect(readFileSync(join(cacheRoot, first.schemaUrl), 'utf8')).toBe('original');
  });

  test('interrupting the first build drains it without publishing or reporting one-shot success', async () => {
    const game = makeFakeGame();
    const env = { EXACT_GAME_DEV_CACHE: makeTemp('exact-dev-interrupt-') };
    const before = process.listeners('SIGINT');
    const cache = devCacheRoot(game.dir, env);
    let schemaRuns = 0;
    const run = args => dev(game, ['--port', '0', ...args], {
      env,
      compileWasm: async ({ snapshotDir }) => {
        const interrupt = process.listeners('SIGINT').find(fn => !before.includes(fn));
        interrupt('SIGINT');
        await Bun.sleep(1);
        expect(existsSync(join(cache, 'active-0'))).toBe(true);
        return { ok: true, artifactPath: join(snapshotDir, 'src/lib.rs') };
      },
      generateSchema: async () => {
        schemaRuns++;
        return { ok: true, schemaSource: 'unexpected' };
      },
    });
    await expect(run(['--once'])).rejects.toThrow('interrupted');
    await run([]);
    expect(schemaRuns).toBe(0);
    expect(process.listeners('SIGINT')).toEqual(before);
    expect(existsSync(join(cache, 'active-0'))).toBe(false);
    expect(existsSync(join(cache, 'gen/1'))).toBe(false);
  });

  test('native startup listens before the first snapshot and releases on interruption', async () => {
    const game = makeFakeGame();
    const env = { EXACT_GAME_DEV_CACHE: makeTemp('exact-native-interrupt-') };
    const before = process.listeners('SIGINT');
    const session = dev(game, ['--window', '--once'], { env });
    const interrupt = process.listeners('SIGINT').find(fn => !before.includes(fn));
    interrupt?.('SIGINT');
    await expect(session).rejects.toThrow('interrupted');
    expect(process.listeners('SIGINT')).toEqual(before);
    expect(existsSync(join(devCacheRoot(game.dir, env), 'active-0'))).toBe(false);
  });

  test('concurrent dev commands cannot rewrite a running build and release their slots on failure', async () => {
    const game = makeFakeGame();
    const env = { EXACT_GAME_DEV_CACHE: makeTemp('exact-dev-editors-') };
    const original = readFileSync(join(game.dir, 'src/lib.rs'), 'utf8');
    const paths = [];
    const observed = [];
    const run = () => dev(game, ['--port', '0', '--once'], {
      env,
      compileWasm: async ({ snapshotDir }) => {
        paths.push(snapshotDir);
        if (paths.length === 1) {
          writeFileSync(join(game.dir, 'src/lib.rs'), 'new edit');
          await expect(run()).rejects.toThrow('stop after reading');
        }
        observed.push(readFileSync(join(snapshotDir, 'src/lib.rs'), 'utf8'));
        return { ok: false, stderr: 'stop after reading' };
      },
    });
    await expect(run()).rejects.toThrow('stop after reading');
    await expect(run()).rejects.toThrow('stop after reading');
    expect(observed).toEqual(['new edit', original, 'new edit']);
    expect(paths[0]).not.toBe(paths[1]);
    expect(paths[2]).toBe(paths[0]);
  });

  test('a page that restarts in another build directory keeps the old rollback URLs', async () => {
    const game = makeFakeGame();
    const env = { EXACT_GAME_DEV_CACHE: makeTemp('exact-dev-rollback-') };
    const root = devCacheRoot(game.dir, env);
    const source = join(game.dir, 'src/lib.rs');
    const run = before => dev(game, ['--port', '0', '--once'], {
      env,
      compileWasm: async ({ snapshotDir }) => {
        await before?.();
        return { ok: true, artifactPath: join(snapshotDir, 'src/lib.rs') };
      },
      generateSchema: async ({ snapshotDir }) => ({
        ok: true, schemaSource: readFileSync(join(snapshotDir, 'src/lib.rs'), 'utf8'),
      }),
    });
    writeFileSync(source, 'first');
    const first = await run();
    writeFileSync(source, 'second');
    let restarted;
    const other = await run(async () => { restarted = await run(); });
    expect(new Set([first.gen, restarted.gen, other.gen]).size).toBe(3);
    for (const key of ['wasmUrl', 'schemaUrl']) {
      expect(readFileSync(join(root, first[key]), 'utf8')).toBe('first');
      expect(readFileSync(join(root, restarted[key]), 'utf8')).toBe('second');
    }
  });

  test('web dev watches a standalone starter during the first broken build, while --once refuses it', async () => {
    const root = makeTemp('exact-web-watch-');
    const env = { EXACT_GAME_DEV_CACHE: join(root, 'cache') };
    const dir = join(root, 'skiff');
    scaffold({
      ...apart,
      engine: ENGINE,
      dir,
      env,
      state: () => ({ commit: '0'.repeat(40), changed: [] }),
      lock: copiedLock,
      resolved: () => [],
    });
    const game = readGame(dir);
    const source = join(dir, 'src/lib.rs');
    const original = readFileSync(source, 'utf8');
    writeFileSync(source, 'broken');
    const refusal = { ok: false, stderr: 'src/lib.rs:1: expected item' };
    await expect(dev(game, ['--port', '0', '--once'], {
      env,
      compileWasm: async () => refusal,
    })).rejects.toThrow(/src\/lib.rs:1: expected item; fix: .*\.\/game dev --once/);

    const stopped = Promise.withResolvers();
    const artifactPath = join(root, 'compiled.wasm');
    const cache = devCacheRoot(dir, env);
    const timeout = setTimeout(() => stopped.reject(new Error('missed the startup edit')), 10_000);
    try {
      await dev(game, ['--port', '0'], {
        env,
        stopped: stopped.promise,
        compileWasm: async ({ snapshotDir }) => {
          const frozen = readFileSync(join(snapshotDir, 'src/lib.rs'), 'utf8');
          if (frozen === 'broken') {
            writeFileSync(source, original);
            return refusal;
          }
          writeFileSync(artifactPath, frozen);
          return { ok: true, artifactPath };
        },
        generateSchema: async () => {
          stopped.resolve();
          return { ok: true, schemaSource: 'export const seed = 1n;' };
        },
      });
      expect(readFileSync(join(cache, 'gen/1/fixture.wasm'), 'utf8')).toBe(original);
    } finally {
      clearTimeout(timeout);
    }
  }, 15_000);

  test('createLoopController serializes close() and restart() against in-flight reload without TypeError or leaked instances', async () => {
    const game = makeFakeGame();
    const cacheRoot = makeTemp('exact-loop-race-');
    let releaseBuild;
    const liveIds = new Set();
    let seq = 0;

    const makeTrackedFactory = () => async genInfo => {
      const id = ++seq;
      liveIds.add(id);
      let ended = false;
      return {
        async call(op) {
          if (ended) throw new Error('ended');
          if (op === 'warm') return { ok: true, op, surface: false };
          if (op === 'start') return { ok: true, op, tick: 0, hash: `h-${id}` };
          if (op === 'hold') return { ok: true, op, tick: 1, hash: `h-${id}` };
          if (op === 'carry') {
            return { ok: true, op, tick: 1, hash: `h-${id}`, save_hex: '53415645', held: '' };
          }
          if (op === 'adopt') {
            return {
              ok: true,
              op,
              outcome: 'continued',
              refusal: null,
              tick: 1,
              hash: `h-${id}`,
              paused: false,
              ticks_run: 0,
              fork_hash: `f-${id}`,
            };
          }
          if (op === 'draw') return { ok: true, op, drawn: true, frame_bytes: 16 };
          if (op === 'show' || op === 'resume') return { ok: true, op, tick: 1, hash: `h-${id}` };
          if (op === 'end') {
            ended = true;
            liveIds.delete(id);
            return { ok: true, op };
          }
          throw new Error(`unexpected op ${op}`);
        },
        async end() {
          ended = true;
          liveIds.delete(id);
        },
        kill() {
          ended = true;
          liveIds.delete(id);
        },
      };
    };

    // Case 1: close() called while notifyChange() is awaiting build -> no TypeError, zero live instances.
    let buildNum = 0;
    const loop1 = createLoopController({
      game,
      cacheRoot,
      build: async ({ genDir }) => {
        buildNum += 1;
        if (buildNum === 2) {
          await new Promise(r => {
            releaseBuild = r;
          });
        }
        const artifact = join(genDir, 'game.bin');
        writeFileSync(artifact, 'bin');
        return { ok: true, compileMs: 1, artifact };
      },
      spawnInstance: makeTrackedFactory(),
    });
    await loop1.start();
    const pendingReload = loop1.notifyChange();
    await Bun.sleep(10);
    const closing = loop1.close();
    releaseBuild();
    await expect(Promise.all([pendingReload, closing])).resolves.toBeDefined();
    expect(loop1.active).toBeNull();
    expect(liveIds.size).toBe(0);

    // Case 2: restart() called while notifyChange() is awaiting build -> serialized, exactly 1 live instance.
    let buildNum2 = 0;
    let releaseBuild2;
    const loop2 = createLoopController({
      game,
      cacheRoot: makeTemp('exact-loop-race-restart-'),
      build: async ({ genDir }) => {
        buildNum2 += 1;
        if (buildNum2 === 2) {
          await new Promise(r => {
            releaseBuild2 = r;
          });
        }
        const artifact = join(genDir, 'game.bin');
        writeFileSync(artifact, 'bin');
        return { ok: true, compileMs: 1, artifact };
      },
      spawnInstance: makeTrackedFactory(),
    });
    await loop2.start();
    const reload2 = loop2.notifyChange();
    await Bun.sleep(10);
    const restart2 = loop2.restart();
    releaseBuild2();
    const [rReload, rRestart] = await Promise.all([reload2, restart2]);
    expect(rReload.ok).toBe(true);
    expect(rRestart.ok).toBe(true);
    expect(rRestart.outcome).toBe('restarted');
    expect(liveIds.size).toBe(1);
    await loop2.close();
    expect(liveIds.size).toBe(0);
  });

  test('web-worker.mjs serializes onmessage and RAF ticks and guards FFI calls against null ptr after end', async () => {
    const workerSrc = readFileSync(join(ENGINE, 'game/dev/web-worker.mjs'), 'utf8');
    // Execute web-worker.mjs in an isolated fake Worker global to exercise real concurrent
    // adopt + end + resize + RAF ordering deterministically without browser overhead.
    const tmp = makeTemp('exact-web-worker-test-');
    const schemaPath = join(tmp, 'schema.mjs');
    const wirePath = join(tmp, 'wire.mjs');
    const ringPath = join(tmp, 'ring.mjs');
    const repliesPath = join(tmp, 'replies.mjs');
    writeFileSync(schemaPath, 'export const seed = 1n; export const argumentsShape = {}; export const input = {};\n');
    writeFileSync(wirePath, 'export const encode = () => new Uint8Array(0);\n');
    writeFileSync(
      ringPath,
      'export const bindEncoder = () => ({ device: globalThis.__fakeDevice, wasm: globalThis.__fakeWasm, pointer: 42, draw() {} });\n',
    );
    writeFileSync(repliesPath, 'export const decodeReplies = () => [];\n');

    const envScript = `
      const mem = new WebAssembly.Memory({ initial: 1 });
      const u8 = new Uint8Array(mem.buffer);
      let outPtr = 128;
      let outLen = 0;
      const writeJson = obj => {
        const bytes = new TextEncoder().encode(JSON.stringify(obj));
        u8.set(bytes, outPtr);
        outLen = bytes.length;
      };
      const allocPtrs = [];
      let freedCount = 0;
      const fakeWasm = {
        memory: mem,
        session_new: () => 42,
        session_free: p => { if (p === 42) freedCount += 1; },
        panicked: () => 0,
        panic_len: () => 0,
        message: () => 0,
        message_len: () => 0,
        output: () => outPtr,
        output_len: () => outLen,
        next_tick: () => 5n,
        allocate: (p, len) => { allocPtrs.push(p); return 64; },
        adopt_staged: () => { writeJson({ outcome: 'continued', refusal: null, tick: 5, hash: 'aa' }); return 0; },
        probe_fork: () => { writeJson({ paused: false, ticks_run: 1, hash: 'bb' }); return 0; },
        attach: () => { new DataView(mem.buffer, outPtr, 8).setUint32(0, 64, true); new DataView(mem.buffer, outPtr, 8).setUint32(4, 64, true); outLen = 8; return 0; },
        reconcile_actions: () => 0,
        hash: () => { writeJson('aa'); return 0; },
      };
      let releaseAttach;
      let releaseDraw;
      let pendingDraw = false;
      const fakeDevice = {
        hold() {},
        async attach() { await new Promise(r => { releaseAttach = r; }); },
        pending() { return pendingDraw; },
        poll() { return new Uint8Array(0); },
        async settled() { await new Promise(r => { releaseDraw = r; }); pendingDraw = false; },
        async resize() {},
        free() {},
      };
      const replies = [];
      let rafCb = null;
      globalThis.self = globalThis;
      globalThis.postMessage = msg => replies.push(msg);
      globalThis.requestAnimationFrame = cb => { rafCb = cb; return 1; };
      globalThis.cancelAnimationFrame = () => { rafCb = null; };
      globalThis.navigator = {
        gpu: {
          async requestAdapter() { return { async requestDevice() { return { destroy() {} }; } }; },
        },
      };
      globalThis.fetch = async () => ({ ok: true, async arrayBuffer() { return new ArrayBuffer(8); } });
      WebAssembly.compileStreaming = async () => ({});
      globalThis.__fakeDevice = fakeDevice;
      globalThis.__fakeWasm = fakeWasm;

      await import(${JSON.stringify(join(ENGINE, 'game/dev/web-worker.mjs'))});

      self.onmessage({ data: { id: 1, op: 'warm', payload: { gen: 1, wasmUrl: 'http://fake/x.wasm', schemaUrl: ${JSON.stringify(schemaPath)}, wireUrl: ${JSON.stringify(wirePath)}, ringUrl: ${JSON.stringify(ringPath)}, repliesUrl: ${JSON.stringify(repliesPath)}, canvas: { width: 64, height: 64 } } } });
      while (!replies.some(r => r.id === 1)) await Bun.sleep(1);
      if (!replies.find(r => r.id === 1)?.ok) throw new Error('warm failed: ' + JSON.stringify(replies));

      // Post adopt (which suspends in device.attach) AND immediately post end concurrently!
      self.onmessage({ data: { id: 2, op: 'adopt', payload: { save: new Uint8Array([1, 2]), stillHeld: [{ player: 0, action: 'right' }] } } });
      while (!releaseAttach) await Bun.sleep(1);
      self.onmessage({ data: { id: 3, op: 'end', payload: {} } });
      await Bun.sleep(5);
      // end must NOT have freed ptr while adopt is still suspended inside attachSurface.
      const freedMidAdopt = freedCount;
      releaseAttach();
      while (!replies.some(r => r.id === 3)) await Bun.sleep(1);

      console.log(JSON.stringify({ allocPtrs, freedMidAdopt, freedCount, replies }));
      process.exit(0);
    `;
    const run = Bun.spawnSync([process.execPath, '-e', envScript], {
      stdout: 'pipe',
      stderr: 'pipe',
    });
    expect(run.exitCode).toBe(0);
    const out = JSON.parse(run.stdout.toString().trim());
    expect(out.freedMidAdopt).toBe(0);
    expect(out.freedCount).toBe(1);
    expect(out.allocPtrs.every(p => p === 42)).toBe(true);
    expect(out.replies.find(r => r.id === 2)?.ok).toBe(true);
    expect(out.replies.find(r => r.id === 3)?.ok).toBe(true);
    expect(workerSrc).toContain('enqueueWork');
  });
});
