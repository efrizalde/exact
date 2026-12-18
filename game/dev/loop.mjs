// Resident `game dev` loop: event-driven watching, fixed-path frozen snapshots, build
// superseding, immutable generation directories, live O8/O14 whole-instance transactions,
// post-commit O9 witness diffing, `restart`/`back`/`quit`, and loopback web+tune server
// (LLP 1183.009 O6–O17, LLP 1229 D4 Slice 4).
import { existsSync, mkdirSync, readFileSync, rmdirSync, watch as fsWatch, writeFileSync } from 'node:fs';
import { once } from 'node:events';
import { basename, extname, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { scanPaths } from '../scripts/determinism.mjs';
import {
  DEFAULT_BUILD_JOBS,
  buildCacheKey,
  compileNativeCandidate,
  compileSchemaCandidate,
  compileWasmCandidate,
  devCacheRoot,
  generateSchemaSource,
} from './build-cache.mjs';
import { Refusal } from './line.mjs';
import { captureSnapshot, copyGenerationArtifacts } from './snapshot.mjs';

const IGNORE_WATCH = /(?:^|\/)(?:target|dist|dist-kept|node_modules|\.git|engine)(?:\/|$)|\.DS_Store$/;
const DEV_USAGE = 'game dev [--window] [--port N] [--once]';
const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.mjs': 'text/javascript; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.wasm': 'application/wasm',
  '.json': 'application/json; charset=utf-8',
};

/** Parses `game dev` CLI arguments; refuses unknown flags with usage. */
export function parseDevArgs(args = []) {
  const opts = { window: false, port: 8000, once: false };
  for (let i = 0; i < args.length; i += 1) {
    const flag = args[i];
    if (flag === '--window') opts.window = true;
    else if (flag === '--once') opts.once = true;
    else if (flag === '--port') {
      const next = Number(args[++i]);
      if (!Number.isInteger(next) || next < 0 || next > 65535) {
        throw new Refusal(`--port requires an integer 0..65535`, DEV_USAGE);
      }
      opts.port = next;
    } else {
      throw new Refusal(`game dev has no option "${flag}"`, DEV_USAGE);
    }
  }
  return opts;
}

/**
 * Spawns a compiled desktop binary with `--reload-stdio` and exposes an async JSONL `O14` client.
 */
export function spawnNativeInstance(binaryPath, { env = process.env, cwd } = {}) {
  const proc = Bun.spawn([binaryPath, '--reload-stdio'], {
    cwd,
    env,
    stdin: 'pipe',
    stdout: 'pipe',
    stderr: 'pipe',
  });
  const reader = proc.stdout.getReader();
  const dec = new TextDecoder();
  let buf = '';
  const waiters = [];
  let closed = false;
  let closeReason = null;

  (async () => {
    try {
      while (true) {
        const { value, done } = await reader.read();
        if (done) break;
        buf += dec.decode(value, { stream: true });
        let nl;
        while ((nl = buf.indexOf('\n')) >= 0) {
          const line = buf.slice(0, nl).trim();
          buf = buf.slice(nl + 1);
          if (!line) continue;
          const waiter = waiters.shift();
          if (waiter && !waiter.expired) {
            clearTimeout(waiter.timer);
            try {
              waiter.resolve(JSON.parse(line));
            } catch (err) {
              waiter.reject(new Error(`invalid JSONL from instance: ${line} (${err.message})`));
            }
          }
        }
      }
    } catch (err) {
      closeReason = err?.message ?? String(err);
    } finally {
      closed = true;
      while (waiters.length) {
        const waiter = waiters.shift();
        if (!waiter.expired) {
          clearTimeout(waiter.timer);
          waiter.reject(new Error(closeReason ?? 'instance stdout closed before reply'));
        }
      }
    }
  })();

  const call = (op, payload = {}, { timeoutMs = 5_000 } = {}) => {
    if (closed) return Promise.reject(new Error('instance already closed'));
    return new Promise((resolveCall, rejectCall) => {
      const waiter = {
        expired: false,
        timer: null,
        resolve: msg => {
          if (!msg || msg.ok !== true) {
            rejectCall(new Error(msg?.error ?? `O14 op "${op}" refused`));
          } else {
            resolveCall(msg);
          }
        },
        reject: rejectCall,
      };
      waiter.timer = setTimeout(() => {
        waiter.expired = true;
        rejectCall(new Error(`O14 op "${op}" timed out after ${timeoutMs} ms`));
      }, timeoutMs);
      waiters.push(waiter);
      const line = `${JSON.stringify({ op, ...payload })}\n`;
      proc.stdin.write(line);
      proc.stdin.flush?.();
    });
  };

  return {
    call,
    async end() {
      if (!closed) {
        await call('end', {}, { timeoutMs: 1_000 }).catch(() => {});
      }
      try {
        proc.kill();
      } catch {}
      await proc.exited.catch(() => {});
    },
    kill() {
      closed = true;
      try {
        proc.kill();
      } catch {}
    },
  };
}

/**
 * Core resident `game dev` state machine (`LLP 1183.009` O7–O17, `LLP 1229` D4 Slice 4).
 * Decoupled from concrete build/spawn adapters so every law (3–13) is deterministically testable
 * both with doubles and with real compiled Rust game binaries.
 */
export function createLoopController({
  game,
  cacheRoot,
  snapshotDir = join(cacheRoot, 'snapshot'),
  build,
  spawnInstance,
  onRecord = () => {},
  warmBudgetMs = 10_000,
  holdBudgetMs = 2_000,
  surface = false,
  determinismCheck = true,
  env = process.env,
  engineCommit,
}) {
  const gensRoot = join(cacheRoot, 'gen');

  let nextGen = 0;
  let active = null; // { gen, genDir, artifact, instance }
  let kept = null; // { gen, genDir, artifact, carried } for `back` (O11) and O9 witness
  let reloadQueued = false;
  let superseded = false;
  let closed = false;
  let serial = Promise.resolve();
  let txNumber = 0;
  let watcher = null;
  let buildsStarted = 0;
  let snapshotsTaken = 0;
  const records = [];

  const enqueueOp = fn => {
    const next = serial.then(fn, fn);
    serial = next.catch(() => {});
    return next;
  };

  const emit = rec => {
    records.push(rec);
    onRecord(rec);
    return rec;
  };

  async function runWitness({ prevGen, carried, candidateForkHash, candidateInstance, tx }) {
    let witnessInst = null;
    try {
      witnessInst = await spawnInstance(prevGen);
      await witnessInst.call('warm', { surface: false }, { timeoutMs: warmBudgetMs });
      const oldAdopt = await witnessInst.call(
        'adopt',
        {
          save_hex: carried.save_hex,
          allow_restart: false,
          held: carried.held ?? '',
        },
        { timeoutMs: holdBudgetMs },
      );
      if (oldAdopt.paused || oldAdopt.ticks_run === 0) {
        return emit({
          type: 'witness',
          tx,
          gen: active?.gen,
          status: 'paused: no tick ran',
        });
      }
      if (oldAdopt.fork_hash === candidateForkHash) {
        return emit({
          type: 'witness',
          tx,
          gen: active?.gen,
          status: 'no difference in one tick',
          covers: 'simulation state and emissions (not presentation or setup)',
          forkHash: candidateForkHash,
        });
      }
      const oldFork = await witnessInst.call('forked', {}, { timeoutMs: holdBudgetMs }).catch(() => null);
      const newFork = await candidateInstance.call('forked', {}, { timeoutMs: holdBudgetMs }).catch(() => null);
      return emit({
        type: 'witness',
        tx,
        gen: active?.gen,
        status: 'difference in one tick',
        oldForkHash: oldAdopt.fork_hash,
        newForkHash: candidateForkHash,
        hasSaves: Boolean(oldFork?.save_hex && newFork?.save_hex),
      });
    } catch (err) {
      return emit({
        type: 'witness',
        tx,
        gen: active?.gen,
        status: 'old program gave no witness',
        error: err?.message ?? String(err),
      });
    } finally {
      await witnessInst?.end?.().catch(() => {});
    }
  }

  async function start() {
    return enqueueOp(async () => {
      if (closed) return null;
      const t0 = performance.now();
      const snap = captureSnapshot(game, snapshotDir, { engineCommit, env });
      snapshotsTaken += 1;
      const { id: gen, dir: genDir } = reserve(gensRoot, '', nextGen + 1);
      nextGen = gen;
      buildsStarted += 1;
      const built = await build({ snapshotDir, gen, genDir, snap });
      if (closed) return null;
      if (!built?.ok) {
        return emit({
          type: 'transaction',
          tx: ++txNumber,
          gen,
          ok: false,
          outcome: 'build-failed',
          message: built?.message ?? built?.stderr ?? 'initial build failed',
          snapshotMs: snap.snapshotMs,
          compileMs: built?.compileMs ?? 0,
        });
      }
      const inst = await spawnInstance({ gen, genDir, artifact: built.artifact });
      if (closed) {
        inst.kill();
        return null;
      }
      const tWarm = performance.now();
      try {
        await inst.call('warm', { surface }, { timeoutMs: warmBudgetMs });
        const warmMs = Math.round((performance.now() - tWarm) * 100) / 100;
        if (closed) {
          inst.kill();
          return null;
        }
        const started = await inst.call('start', {}, { timeoutMs: holdBudgetMs });
        if (closed) {
          inst.kill();
          return null;
        }
        active = { gen, genDir, artifact: built.artifact, instance: inst };
        return emit({
          type: 'transaction',
          tx: ++txNumber,
          gen,
          ok: true,
          outcome: 'started',
          tick: started.tick,
          hash: started.hash,
          snapshotMs: snap.snapshotMs,
          compileMs: built.compileMs ?? 0,
          warmMs,
          holdMs: 0,
          totalMs: Math.round((performance.now() - t0) * 100) / 100,
        });
      } catch (err) {
        inst.kill();
        throw err;
      }
    });
  }

  async function runOneReload() {
    if (closed || !active) return null;
    const t0 = performance.now();
    const tx = ++txNumber;
    const snap = captureSnapshot(game, snapshotDir, { engineCommit, env });
    snapshotsTaken += 1;

    if (determinismCheck) {
      const srcDir = join(snapshotDir, 'src');
      if (existsSync(srcDir)) {
        const det = await scanPaths([srcDir]);
        if (closed || !active) return null;
        if (!det.ok) {
          return emit({
            type: 'transaction',
            tx,
            ok: false,
            outcome: 'abandoned',
            stage: 'determinism',
            message: `refused reload: ${det.violations.length} determinism violation(s)`,
            violations: det.violations,
            snapshotMs: snap.snapshotMs,
          });
        }
      }
    }

    const { id: gen, dir: genDir } = reserve(gensRoot, '', nextGen + 1);
    nextGen = gen;
    buildsStarted += 1;
    const built = await build({ snapshotDir, gen, genDir, snap });

    if (closed || !active) {
      return null;
    }

    const attempt = {
      type: 'transaction',
      tx,
      gen,
      snapshotMs: snap.snapshotMs,
      compileMs: built?.compileMs ?? 0,
    };

    // Law 7: an edit arriving during a build supersedes this candidate before staging.
    if (superseded) {
      return emit({
        ...attempt,
        ok: false,
        outcome: 'superseded',
      });
    }

    if (!built?.ok) {
      return emit({
        ...attempt,
        ok: false,
        outcome: 'abandoned',
        stage: 'build',
        message: built?.message ?? built?.stderr ?? 'candidate build failed',
      });
    }

    // Step 2: Warm candidate while old instance keeps playing (O8).
    let cand = null;
    const tWarm = performance.now();
    try {
      cand = await spawnInstance({ gen, genDir, artifact: built.artifact });
      if (closed || !active) {
        cand.kill();
        return null;
      }
      await cand.call('warm', { surface }, { timeoutMs: warmBudgetMs });
    } catch (err) {
      cand?.kill?.();
      if (closed || !active) return null;
      return emit({
        ...attempt,
        ok: false,
        outcome: 'abandoned',
        stage: 'warm',
        message: err?.message ?? String(err),
        warmMs: Math.round((performance.now() - tWarm) * 100) / 100,
      });
    }
    const warmMs = Math.round((performance.now() - tWarm) * 100) / 100;

    if (closed || !active) {
      cand.kill();
      return null;
    }

    if (superseded) {
      cand.kill();
      return emit({ type: 'transaction', tx, gen, ok: false, outcome: 'superseded' });
    }

    // Steps 3–5: Hold old -> carry -> adopt -> draw -> commit or abandon (O8).
    const old = active;
    const tHold = performance.now();
    let carried = null;
    try {
      await old.instance.call('hold', {}, { timeoutMs: holdBudgetMs });
      carried = await old.instance.call('carry', {}, { timeoutMs: holdBudgetMs });
      const adopted = await cand.call(
        'adopt',
        {
          save_hex: carried.save_hex,
          allow_restart: true,
          held: carried.held ?? '',
        },
        { timeoutMs: holdBudgetMs },
      );
      await cand.call('draw', {}, { timeoutMs: holdBudgetMs });
      const holdMs = Math.round((performance.now() - tHold) * 100) / 100;
      if (holdMs > holdBudgetMs) {
        throw new Error(`hold exceeded ${holdBudgetMs} ms budget (${holdMs} ms)`);
      }
      if (closed || active !== old) {
        cand.kill();
        return null;
      }
      await cand.call('show', {}, { timeoutMs: holdBudgetMs });
      await old.instance.end();

      const prevGen = { gen: old.gen, genDir: old.genDir, artifact: old.artifact };
      kept = { ...prevGen, carried };
      active = { gen, genDir, artifact: built.artifact, instance: cand };

      const rec = emit({
        ...attempt,
        ok: true,
        outcome: adopted.outcome,
        refusal: adopted.refusal ?? null,
        paused: Boolean(adopted.paused),
        tick: adopted.tick,
        hash: adopted.hash,
        forkHash: adopted.fork_hash,
        warmMs,
        holdMs,
        totalMs: Math.round((performance.now() - t0) * 100) / 100,
      });

      // O9: post-commit out-of-band witness only for `continued` and unpaused worlds.
      if (!closed && adopted.outcome === 'continued' && !adopted.paused && adopted.ticks_run > 0) {
        await runWitness({
          prevGen,
          carried,
          candidateForkHash: adopted.fork_hash,
          candidateInstance: cand,
          tx,
        });
      }
      return rec;
    } catch (err) {
      cand.kill();
      if (!closed && active === old) {
        await old.instance.call('resume', {}, { timeoutMs: holdBudgetMs }).catch(() => {});
      }
      if (closed) return null;
      return emit({
        ...attempt,
        ok: false,
        outcome: 'abandoned',
        stage: 'hold',
        message: err?.message ?? String(err),
        warmMs,
        holdMs: Math.round((performance.now() - tHold) * 100) / 100,
      });
    }
  }

  async function notifyChange() {
    if (closed || !active) return null;
    if (reloadQueued) {
      superseded = true;
      return null;
    }
    reloadQueued = true;
    return enqueueOp(async () => {
      let last = null;
      try {
        do {
          superseded = false;
          if (closed || !active) break;
          last = await runOneReload();
        } while (superseded && !closed && active);
      } finally {
        reloadQueued = false;
      }
      return last;
    });
  }

  /** `restart` (O15): starts a fresh staged world at tick 0 under the current generation. */
  async function restart() {
    return enqueueOp(async () => {
      if (closed || !active) throw new Error('no active generation to restart');
      const tx = ++txNumber;
      const old = active;
      const t0 = performance.now();
      let cand = null;
      try {
        cand = await spawnInstance({ gen: old.gen, genDir: old.genDir, artifact: old.artifact });
        if (closed) {
          cand.kill();
          return null;
        }
        await cand.call('warm', { surface }, { timeoutMs: warmBudgetMs });
        if (closed) {
          cand.kill();
          return null;
        }
        await old.instance.call('hold', {}, { timeoutMs: holdBudgetMs });
        const carried = await old.instance.call('carry', {}, { timeoutMs: holdBudgetMs });
        const started = await cand.call('start', {}, { timeoutMs: holdBudgetMs });
        if (closed) {
          cand.kill();
          return null;
        }
        await old.instance.end();
        kept = { gen: old.gen, genDir: old.genDir, artifact: old.artifact, carried };
        active = { ...old, instance: cand };
        return emit({
          type: 'transaction',
          tx,
          gen: old.gen,
          ok: true,
          outcome: 'restarted',
          reason: 'author requested restart',
          tick: started.tick,
          hash: started.hash,
          totalMs: Math.round((performance.now() - t0) * 100) / 100,
        });
      } catch (err) {
        cand?.kill?.();
        if (!closed && active === old) {
          await old.instance.call('resume', {}, { timeoutMs: holdBudgetMs }).catch(() => {});
        }
        if (closed) return null;
        return emit({
          type: 'transaction',
          tx,
          gen: old.gen,
          ok: false,
          outcome: 'abandoned',
          stage: 'restart',
          message: err?.message ?? String(err),
        });
      }
    });
  }

  /** `back` (O11/O15): returns immediately to the kept previous generation + carried record. */
  async function back() {
    return enqueueOp(async () => {
      if (closed) return null;
      if (!kept) {
        return emit({
          type: 'transaction',
          tx: ++txNumber,
          ok: false,
          outcome: 'refused',
          message: 'no kept previous generation to roll back to',
        });
      }
      const tx = ++txNumber;
      const target = kept;
      const old = active;
      const t0 = performance.now();
      let restored = null;
      try {
        restored = await spawnInstance({
          gen: target.gen,
          genDir: target.genDir,
          artifact: target.artifact,
        });
        if (closed) {
          restored.kill();
          return null;
        }
        await restored.call('warm', { surface }, { timeoutMs: warmBudgetMs });
        if (closed) {
          restored.kill();
          return null;
        }
        const adopted = await restored.call(
          'adopt',
          {
            save_hex: target.carried.save_hex,
            allow_restart: false,
            held: target.carried.held ?? '',
          },
          { timeoutMs: holdBudgetMs },
        );
        await restored.call('draw', {}, { timeoutMs: holdBudgetMs });
        if (closed) {
          restored.kill();
          return null;
        }
        await restored.call('show', {}, { timeoutMs: holdBudgetMs });
        await old?.instance?.end?.().catch(() => {});
        active = {
          gen: target.gen,
          genDir: target.genDir,
          artifact: target.artifact,
          instance: restored,
        };
        return emit({
          type: 'transaction',
          tx,
          gen: target.gen,
          ok: true,
          outcome: 'rolled-back',
          tick: adopted.tick,
          hash: adopted.hash,
          totalMs: Math.round((performance.now() - t0) * 100) / 100,
        });
      } catch (err) {
        restored?.kill?.();
        if (closed) return null;
        return emit({
          type: 'transaction',
          tx,
          gen: target.gen,
          ok: false,
          outcome: 'abandoned',
          stage: 'back',
          message: err?.message ?? String(err),
        });
      }
    });
  }

  /** Event-driven filesystem watch (zero polling, Law 10). */
  function startWatching() {
    if (watcher || closed) return watcher;
    watcher = fsWatch(game.dir, { recursive: true }, (_event, filename) => {
      if (!filename || closed) return;
      const rel = String(filename).replace(/\\/g, '/');
      if (IGNORE_WATCH.test(rel)) return;
      notifyChange().catch(() => {});
    });
    return watcher;
  }

  async function close() {
    closed = true;
    superseded = false;
    try {
      watcher?.close?.();
    } catch {}
    watcher = null;
    // Wait for any in-flight lifecycle operation to observe `closed` and finish
    // cleaning up candidates before terminating the active instance.
    await enqueueOp(async () => {
      if (active) {
        await active.instance.end().catch(() => {});
        active = null;
      }
    });
  }

  return {
    start,
    notifyChange,
    restart,
    back,
    startWatching,
    close,
    get active() {
      return active;
    },
    get kept() {
      return kept;
    },
    get stats() {
      return { buildsStarted, snapshotsTaken, records: records.length };
    },
    records,
  };
}

/**
 * Loopback HTTP + SSE server for web `game dev` (`LLP 1183.009` O6–O15; `LLP 1229` D4 Slice 4).
 * Serves immutable `/gen/<n>/*` artifacts, `/dev/web-shell.mjs`, `/dev/web-worker.mjs`,
 * `/dev/reload/stream` SSE, and mounts `tuneHandler` (`/tune/*`) when `looks` are declared.
 */
export function startWebReloadServer({
  game,
  cacheRoot,
  port = 0,
  tuneHandler = null,
  keyMap = {},
  defaultArgs,
}) {
  const streams = new Set();
  const gensRoot = join(cacheRoot, 'gen');
  const devRoot = import.meta.dir;
  const webRoot = resolve(import.meta.dir, '../web');
  const engineRoot = resolve(import.meta.dir, '../..');
  const modules = new Map([
    ['/dev/web-shell.mjs', join(devRoot, 'web-shell.mjs')],
    ['/dev/web-worker.mjs', join(devRoot, 'web-worker.mjs')],
    ['/dev/wire.mjs', join(webRoot, 'wire.mjs')],
    ['/dev/ring/ring.mjs', join(engineRoot, 'gpu/ring/ring.mjs')],
    ['/dev/ring/command-reader.mjs', join(engineRoot, 'gpu/ring/command-reader.mjs')],
    ['/dev/ring/reply-schema.mjs', join(engineRoot, 'gpu/ring/reply-schema.mjs')],
    ['/dev/ring/shared/replies.mjs', join(engineRoot, 'gpu/web/shared/replies.mjs')],
  ]);
  // Use the same page input seam as a delivery. The author still owns the module
  // that calls open, and only the reload shell transfers a presentation canvas.
  const host = readFileSync(join(webRoot, 'host.mjs'), 'utf8');
  const keys = host.match(/\/\* PAGE_KEYS \*\/([\s\S]*?)\/\* PAGE_KEYS_END \*\//);
  if (!keys) throw new Error('missing page input binding; fix: restore PAGE_KEYS in game/web/host.mjs');
  // Importing the host reserves startup for the author, even if play waits
  // for a button. The default for a bare canvas imports it only as needed.
  const pageHost = `import { mountReloadShell } from '/dev/web-shell.mjs';
const mounted = Promise.withResolvers();
window.__exactReloadReady = mounted.promise;
export async function open(canvas, options = {}) {
  if (window.__exactReload?.canvas === canvas) return window.__exactReload.ready;
  const shell = mountReloadShell(canvas, options, ${JSON.stringify({ keyMap, defaultArgs })}, bind);
  window.__exactReload = shell;
  mounted.resolve(shell);
  window.__exactReloadReady = Promise.resolve(shell);
  return shell.ready;
}
function bind({ canvas, options, keys, BRIDGE, held, contacts, buttons, listen, request, failure }) {
  ${keys[1]}
  listen(document, 'visibilitychange', e => { if (document.hidden) release(e); });
}`;
  let generation;
  let diagnostic;

  const broadcast = (eventName, payload) => {
    let chunk = `event: ${eventName}\ndata: ${JSON.stringify(payload)}\n\n`;
    if (eventName === 'generation') {
      chunk = `id: ${crypto.randomUUID()}\n${chunk}`;
      generation = chunk;
      diagnostic = null;
    } else if (eventName === 'retry') chunk = generation;
    else if (eventName === 'diagnostic') diagnostic = chunk;
    for (const c of streams) {
      try {
        c.enqueue(chunk);
      } catch {
        streams.delete(c);
      }
    }
  };

  const server = Bun.serve({
    hostname: '127.0.0.1',
    port,
    async fetch(request) {
      const { pathname } = new URL(request.url);
      if (tuneHandler && pathname.startsWith('/tune/')) {
        const res = await tuneHandler(request);
        if (res) return res;
      }
      if (pathname === '/dev/reload/stream') {
        server.timeout(request, 0);
        let ctrl;
        const body = new ReadableStream({
          start(c) {
            ctrl = c;
            streams.add(c);
            if (generation) c.enqueue(generation);
            if (diagnostic) c.enqueue(diagnostic);
          },
          cancel() {
            streams.delete(ctrl);
          },
        });
        return new Response(body, {
          headers: { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store' },
        });
      }
      if (pathname === '/host.mjs') {
        return new Response(pageHost, { headers: { 'Content-Type': MIME['.mjs'] } });
      }
      if (modules.has(pathname)) {
        return new Response(Bun.file(modules.get(pathname)), { headers: { 'Content-Type': MIME['.mjs'] } });
      }
      if (pathname.startsWith('/dev/ring/') || pathname.startsWith('/gen/')) {
        if (pathname.includes('..')) return new Response('Forbidden', { status: 403 });
        const file = pathname.startsWith('/gen/')
          ? join(gensRoot, pathname.slice('/gen/'.length))
          : join(webRoot, pathname.slice('/dev/'.length));
        if (!existsSync(file)) return new Response('Not found', { status: 404 });
        return new Response(Bun.file(file), {
          headers: { 'Content-Type': MIME[extname(file)] ?? 'application/octet-stream' },
        });
      }
      if (pathname === '/favicon.ico') return new Response(null, { status: 204 });
      if (pathname === '/' || pathname === '/index.html') {
        const htmlPath = join(game.dir, 'web/index.html');
        const rawHtml = existsSync(htmlPath)
          ? readFileSync(htmlPath, 'utf8')
          : '<!doctype html><meta charset="utf-8"><canvas id="game" width="640" height="360"></canvas>';
        const html = rawHtml + `
<script type="module">
window.addEventListener('load', async () => {
  const canvas = document.querySelector('canvas');
  if (canvas && !window.__exactReloadReady) {
    const { open } = await import('./host.mjs');
    window.game = open(canvas);
  }
}, { once: true });
</script>`;
        return new Response(html, { headers: { 'Content-Type': MIME['.html'] } });
      }
      return new Response('Not found', { status: 404 });
    },
  });

  return {
    url: `http://127.0.0.1:${server.port}`,
    port: server.port,
    broadcast,
    stop() {
      for (const c of streams) {
        try {
          c.close();
        } catch {}
      }
      streams.clear();
      server.stop(true);
    },
  };
}

/**
 * Reads optional `keyMap` (`keys`) and `defaultArgs` (`start({})`) from `<game.dir>/page.mjs`
 * so the web dev shell binds keyboard controls and initial arguments automatically.
 */
export async function loadPageShellOptions(gameDir) {
  const pageFile = join(gameDir, 'page.mjs');
  if (!existsSync(pageFile)) return { keyMap: {}, defaultArgs: undefined };
  const mod = await import(`${pathToFileURL(resolve(pageFile)).href}?t=${Date.now()}`);
  const desc = mod?.default ?? {};
  const keyMap = desc.keys && typeof desc.keys === 'object' ? desc.keys : {};
  const defaultArgs =
    typeof desc.start === 'function' ? desc.start({}) : desc.defaultArgs;
  return { keyMap, defaultArgs };
}

/**
 * Serialized, coalescing web build + generation broadcaster used by default `game dev`.
 * Ensures only one generation uses `snapshotDir` at a time, writes both `fixture.wasm` and
 * `schema.mjs` into each immutable `/gen/<id>/`, and broadcasts generations strictly in order.
 */
export function createWebBuildLoop({
  game,
  cacheRoot,
  snapshotDir = join(cacheRoot, 'snapshot'),
  engineCommit,
  webServer,
  compileWasm,
  compileSchema,
  generateSchema,
  signal,
  singleBuild = false,
  env = process.env,
}) {
  const jobs = Number(env.CARGO_BUILD_JOBS ?? DEFAULT_BUILD_JOBS);
  let currentRun = null;
  let pending = false;
  let published = null;

  async function runOnce() {
    let stage = 'snapshot';
    const timings = {};
    async function timed(run, key, limit) {
      const started = performance.now();
      let result;
      try {
        const budget = limit ? { ...env, CARGO_BUILD_JOBS: String(limit) } : env;
        result = await run({ game, snapshotDir, env: budget });
        if (!result?.ok) {
          const part = key === 'compileMs' ? 'build' : 'schema';
          throw new Error(result?.stderr || result?.message || `no output from ${part}`);
        }
        return result;
      } finally {
        timings[key] = (timings[key] ?? 0) + (result?.[key] ?? Math.round(performance.now() - started));
      }
    }
    try {
      const { digest, snapshotMs } = captureSnapshot(game, snapshotDir, { engineCommit, env });
      if (digest === published?.digest) {
        webServer.broadcast('retry');
        if (published.failedEdit) webServer.broadcast('diagnostic', { message: null });
        published.failedEdit = false;
        return published.result;
      }

      stage = 'build';
      let built;
      if (published && compileSchema && Number.isSafeInteger(jobs) && jobs > 1 && existsSync(join(snapshotDir, 'Cargo.lock'))) {
        // Each target has its own directory. Even a failed edit must release both
        // readers before the next snapshot overwrites their source files.
        const [wasm, shape] = await Promise.allSettled([
          timed(compileWasm, 'compileMs', Math.ceil(jobs / 2)),
          timed(compileSchema, 'schemaMs', Math.floor(jobs / 2)),
        ]);
        if (wasm.status === 'rejected') throw wasm.reason;
        if (shape.status === 'rejected') {
          stage = 'schema';
          throw shape.reason;
        }
        built = wasm.value;
      } else {
        built = await timed(compileWasm, 'compileMs');
      }
      if (pending || signal?.aborted) return;
      // The schema runs game code. Only run it for a current, successful build.
      stage = 'schema';
      const schema = await timed(generateSchema, 'schemaMs');
      if (pending || signal?.aborted) return;
      stage = 'publish';
      const { id, dir: genDir } = reserve(join(cacheRoot, 'gen'), '', (published?.result.gen ?? 0) + 1);
      copyGenerationArtifacts([{ from: built.artifactPath, to: 'fixture.wasm' }], genDir);
      writeFileSync(join(genDir, 'schema.mjs'), schema.schemaSource);
      const info = {
        gen: id,
        digest,
        wasmUrl: `/gen/${id}/fixture.wasm`,
        schemaUrl: `/gen/${id}/schema.mjs`,
        snapshotMs,
        ...timings,
      };
      webServer.broadcast('generation', info);
      published = { digest, result: { ok: true, ...info } };
      console.log(`game dev: gen ${id} ready (snapshot ${snapshotMs} ms, compile ${timings.compileMs} ms, schema ${timings.schemaMs} ms)`);
      return published.result;
    } catch (error) {
      if (pending || signal?.aborted) return;
      if (published) published.failedEdit = true;
      const detail = String(error?.message ?? error).trim().replaceAll(snapshotDir, game.dir);
      const ms = stage === 'build' ? timings.compileMs : stage === 'schema' ? timings.schemaMs : undefined;
      const problem = `${stage} failed${ms == null ? '' : ` (${ms} ms)`}: ${detail}`;
      if (singleBuild) throw new Refusal(problem, 'correct the error and run ./game dev --once again');
      const message = `${problem}\nfix: correct the error and save again to retry`;
      console.error(`game dev: ${message}`);
      webServer.broadcast('diagnostic', { stage, message, ...timings });
      return { ok: false, stage, message, ...timings };
    }
  }

  async function drain() {
    let latest;
    try {
      do {
        pending = false;
        latest = await runOnce();
      } while (pending && !signal?.aborted);
      return latest;
    } finally {
      currentRun = null;
    }
  }

  function trigger() {
    if (signal?.aborted) return;
    pending = true;
    currentRun ??= Promise.resolve().then(drain);
    return currentRun;
  }

  return { trigger, idle: () => currentRun };
}

// Creating a directory reserves its number across processes. Published
// generations keep theirs permanently, even after an editor restarts.
function reserve(root, prefix, first) {
  mkdirSync(root, { recursive: true });
  for (let id = first; ; id++) {
    const dir = join(root, prefix + id);
    try {
      mkdirSync(dir);
      return { id, dir };
    } catch (error) {
      if (error.code !== 'EEXIST') throw error;
    }
  }
}

export async function dev(game, args = [], seams = {}) {
  const opts = parseDevArgs(args);
  const env = seams.env ?? process.env;
  const root = devCacheRoot(game.dir, env);
  const { id, dir } = reserve(root, 'active-', 0);
  const stop = new AbortController();
  const interrupt = () => stop.abort();
  process.once('SIGINT', interrupt);
  try {
    const buildRoot = id ? join(root, `slot-${id}`) : root;
    const result = await runDev(game, opts, seams, env, root, buildRoot, stop.signal);
    if (opts.once && stop.signal.aborted) throw new Refusal('build interrupted', 'retry the command');
    return result;
  } finally {
    process.off('SIGINT', interrupt);
    rmdirSync(dir);
  }
}

async function runDev(game, opts, seams, env, cacheRoot, buildRoot, signal) {
  const commit =
    game.line ??
    Bun.spawnSync(['git', '-C', game.engine, 'rev-parse', 'HEAD'], { stdout: 'pipe' })
      .stdout.toString()
      .trim();

  const shared = { game, cacheRoot, snapshotDir: join(buildRoot, 'snapshot'), engineCommit: commit, env };
  const forTarget = (target, compile) => {
    const key = buildCacheKey({ engineCommit: commit, target });
    const targetDir = join(buildRoot, 'target', key);
    return inputs => compile({ ...inputs, targetDir });
  };

  if (opts.window) {
    const compile = forTarget('host', compileNativeCandidate);
    const loop = createLoopController({
      ...shared,
      build: async ({ snapshotDir, genDir }) => {
        const res = await compile({ game, snapshotDir, env });
        if (!res.ok) return res;
        const copied = copyGenerationArtifacts([{ from: res.artifactPath, to: basename(res.artifactPath) }], genDir);
        return { ok: true, compileMs: res.compileMs, artifact: copied.files[0] };
      },
      spawnInstance: ({ artifact }) => spawnNativeInstance(artifact, { env }),
      onRecord: rec => console.log(JSON.stringify(rec)),
    });
    let input;
    signal.addEventListener('abort', () => loop.close());
    try {
      const first = await loop.start();
      if (signal.aborted) return;
      if (!first.ok) throw new Refusal(first.message ?? 'game dev failed to start', 'fix the build error above');
      if (opts.once) return first;
      loop.startWatching();
      console.log('game dev: watching (commands: restart | back | quit)');
      const decoder = new TextDecoder();
      input = Bun.stdin.stream().getReader();
      signal.addEventListener('abort', () => input.cancel());
      while (!signal.aborted) {
        const { value, done } = await input.read();
        if (done) return;
        for (const word of decoder.decode(value).split('\n').map(s => s.trim())) {
          if (word === 'quit' || signal.aborted) return;
          if (word === 'restart') await loop.restart();
          else if (word === 'back') await loop.back();
        }
      }
    } finally {
      await loop.close();
      input?.releaseLock();
    }
    return;
  }

  const page = await loadPageShellOptions(game.dir);
  const webServer = startWebReloadServer({ game, cacheRoot, port: opts.port, ...page });
  const buildLoop = createWebBuildLoop({
    ...shared,
    signal,
    webServer,
    singleBuild: opts.once,
    compileWasm: seams.compileWasm ?? forTarget('wasm32', compileWasmCandidate),
    compileSchema: seams.compileSchema ?? forTarget('host', compileSchemaCandidate),
    generateSchema: seams.generateSchema ?? forTarget('host', generateSchemaSource),
  });

  let watcher;
  try {
    if (opts.once) return await buildLoop.trigger();
    watcher = fsWatch(game.dir, { recursive: true }, (_ev, filename) => {
      if (!filename || !IGNORE_WATCH.test(String(filename).replace(/\\/g, '/'))) buildLoop.trigger();
    });
    console.log(`game dev: serving ${webServer.url}`);
    await buildLoop.trigger();
    if (!signal.aborted) await (seams.stopped ?? once(signal, 'abort'));
  } finally {
    watcher?.close();
    webServer.stop();
    await buildLoop.idle();
  }
}
