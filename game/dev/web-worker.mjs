// Development-only O14 reload worker (LLP 1183.009 O6–O14, LLP 1229 D4 Slice 3).
// Lives strictly under `game/dev/` (zero shipped bytes in `game/web/` delivery bundles).
// Answers the ten O14 commands (`warm`, `hold`, `carry`, `adopt`, `draw`, `show`, `resume`,
// `end`, `forked`, `content`) plus `start`, `input`, `resize`, and `status` for one
// generation's Wasm module bound to `gpu/ring/ring.mjs`.

let wasm = null;
let ptr = 0;
let device = null;
let submitFrame = null;
let rawDevice = null;
let canvasRef = null;
let schema = null;
let wire = null;
let ring = null;
let repliesMod = null;
let generation = 0;
let submission = 0n;
let held = true;
let staged = false;
let stopped = false;
let raf = null;
let canvasSize = [640, 360, 1];
let currentArgs = new Uint8Array(0);
let currentSeed = 1n;
let serial = Promise.resolve();

const enc = new TextEncoder();
const dec = new TextDecoder();

const ensureLive = () => {
  if (stopped || !wasm || !ptr) throw new Error('worker stopped');
};

const enqueueWork = fn => {
  const next = serial.then(fn, fn);
  serial = next.catch(() => {});
  return next;
};

const outBytes = () => new Uint8Array(wasm.memory.buffer, wasm.output(ptr), wasm.output_len(ptr));
const msgText = () => {
  const plen = wasm?.panic_len?.() ?? 0;
  if (plen > 0) {
    return dec.decode(new Uint8Array(wasm.memory.buffer, wasm.panic_message(), plen));
  }
  if (!wasm || !ptr) return '';
  return dec.decode(new Uint8Array(wasm.memory.buffer, wasm.message(ptr), wasm.message_len(ptr)));
};
const refused = (prefix = '') => {
  const text = msgText();
  return Error(prefix ? `${prefix}${text}` : text || 'encoder refused');
};

function putBytes(bytes) {
  ensureLive();
  const addr = wasm.allocate(ptr, bytes.length);
  if (!addr && bytes.length > 0) throw new Error(msgText() || 'wasm allocate failed');
  if (bytes.length > 0) new Uint8Array(wasm.memory.buffer, addr, bytes.length).set(bytes);
}

function callWasm(name, ...args) {
  ensureLive();
  if (wasm.panicked(ptr)) throw new Error(`poisoned session: ${msgText()}`);
  const rc = wasm[name](ptr, ...args);
  if (rc !== 0) throw new Error(msgText() || `${name} refused (${rc})`);
}

function pixels() {
  const o = outBytes();
  const v = new DataView(o.buffer, o.byteOffset, 8);
  return [v.getUint32(0, true), v.getUint32(4, true)];
}

function readTurn() {
  const o = outBytes();
  const v = new DataView(o.buffer, o.byteOffset, o.byteLength);
  return {
    draw: Boolean(o[0] & 1),
    rest: Boolean(o[0] & 2),
    phase: v.getFloat32(1, true),
    ticks: v.getUint32(5, true),
  };
}

function stopLoop() {
  if (raf !== null) {
    cancelAnimationFrame(raf);
    raf = null;
  }
}

async function attachSurface() {
  if (!device || !canvasRef) return;
  ensureLive();
  callWasm('attach', 0, canvasSize[0], canvasSize[1], canvasSize[2]);
  const [w, h] = pixels();
  canvasRef.width = w;
  canvasRef.height = h;
  await device.attach(0, canvasRef);
  ensureLive();
}

async function drain() {
  if (!device) return;
  while (!stopped && device && device.pending()) {
    const replies = repliesMod.decodeReplies(device.poll());
    for (const r of replies) {
      if (r.body.name === 'DeviceLost') throw new Error('WebGPU device lost');
      if (r.body.name === 'Refused' || r.body.name === 'Fault') {
        throw new Error(r.body.reason ?? r.body.refusal?.reason ?? 'GPU frame refused');
      }
    }
    if (!stopped && device && device.pending()) await device.settled();
  }
  ensureLive();
}

async function drawOnce(phase = 1.0) {
  ensureLive();
  if (!device || !submitFrame) return { drawn: false, frameBytes: 0 };
  submitFrame(++submission, 0, phase);
  const frameBytes = outBytes().length;
  await drain();
  return { drawn: true, frameBytes };
}

function scheduleTick() {
  if (held || staged || stopped || raf !== null) return;
  raf = requestAnimationFrame(now => {
    raf = null;
    if (held || staged || stopped) return;
    enqueueWork(async () => {
      if (held || staged || stopped || !wasm || !ptr) return;
      try {
        callWasm('live', now);
        const turn = readTurn();
        if (turn.draw) await drawOnce(turn.phase);
        if (!turn.rest && !held && !staged && !stopped) scheduleTick();
      } catch (err) {
        if (stopped) return;
        stopLoop();
        postMessage({ type: 'failure', generation, error: String(err?.message ?? err) });
      }
    });
  });
}

function packAdoptPayload(argsBytes, seedBigInt, saveBytes) {
  const buf = new Uint8Array(4 + argsBytes.length + 8 + saveBytes.length);
  const view = new DataView(buf.buffer);
  view.setUint32(0, argsBytes.length, true);
  buf.set(argsBytes, 4);
  view.setBigUint64(4 + argsBytes.length, seedBigInt, true);
  buf.set(saveBytes, 4 + argsBytes.length + 8);
  return buf;
}

const handlers = {
  async warm({
    gen,
    wasmUrl,
    schemaUrl,
    wireUrl,
    ringUrl,
    repliesUrl = '/dev/ring/shared/replies.mjs',
    canvas,
    width,
    height,
    scale,
    defaultArgs,
  }) {
    generation = gen;
    canvasRef = canvas ?? null;
    canvasSize = [width ?? 640, height ?? 360, scale ?? 1];
    [schema, wire, ring, repliesMod] = await Promise.all([
      import(schemaUrl),
      import(wireUrl),
      import(ringUrl),
      import(repliesUrl),
    ]);
    currentSeed = BigInt(schema.seed ?? 1n);
    const argsVal =
      defaultArgs ??
      schema.defaultArgs ??
      (typeof schema.start === 'function' ? schema.start({}) : {});
    currentArgs = wire.encode(argsVal, schema.argumentsShape);

    const response = await fetch(wasmUrl);
    if (!response.ok) throw new Error(`failed to fetch ${wasmUrl} (${response.status})`);
    const module = WebAssembly.compileStreaming
      ? await WebAssembly.compileStreaming(response)
      : await WebAssembly.compile(await response.arrayBuffer());

    if (stopped) throw new Error('worker stopped');
    if (canvasRef && navigator.gpu) {
      let adapter = await navigator.gpu.requestAdapter();
      if (stopped) throw new Error('worker stopped');
      if (!adapter) adapter = await navigator.gpu.requestAdapter({ forceFallbackAdapter: true });
      if (stopped) throw new Error('worker stopped');
      if (!adapter) throw new Error('WebGPU adapter unavailable');
      rawDevice = await adapter.requestDevice();
      if (stopped) {
        rawDevice.destroy?.();
        rawDevice = null;
        throw new Error('worker stopped');
      }
      const binding = ring.bindEncoder(rawDevice, module, {
        identity: BigInt(generation),
        refused,
      });
      device = binding.device;
      wasm = binding.wasm;
      ptr = binding.pointer;
      submitFrame = binding.draw;
      device.hold(true);
    } else {
      const instance = await WebAssembly.instantiate(module, {});
      if (stopped) throw new Error('worker stopped');
      wasm = instance.exports;
      ptr = wasm.session_new(generation, BigInt(generation));
    }
    if (!ptr) throw new Error('session_new returned null');
    return { generation, surface: Boolean(device), actions: schema.actions };
  },

  async start({ argsBytes, seed } = {}) {
    if (argsBytes) currentArgs = new Uint8Array(argsBytes);
    if (seed !== undefined) currentSeed = BigInt(seed);
    const init = new Uint8Array(currentArgs.length + 8);
    init.set(currentArgs, 0);
    new DataView(init.buffer).setBigUint64(currentArgs.length, currentSeed, true);
    putBytes(init);
    callWasm('make');
    await attachSurface();
    staged = false;
    held = false;
    device?.hold?.(false);
    await drawOnce(1.0);
    callWasm('clock', 2);
    scheduleTick();
    callWasm('hash');
    return {
      tick: Number(wasm.next_tick(ptr)),
      hash: dec.decode(outBytes()),
      surface: Boolean(device),
    };
  },

  async hold() {
    held = true;
    stopLoop();
    device?.hold?.(true);
    callWasm('hash');
    return { tick: Number(wasm.next_tick(ptr)), hash: dec.decode(outBytes()) };
  },

  async carry() {
    held = true;
    stopLoop();
    device?.hold?.(true);
    callWasm(wasm.save_with_content ? 'save_with_content' : 'save');
    const save = new Uint8Array(outBytes());
    let holding = [];
    if (wasm.holding_actions) {
      callWasm('holding_actions');
      holding = dec
        .decode(outBytes())
        .split('\n')
        .filter(Boolean)
        .map(line => {
          const [player, action] = line.split('\t');
          return { player: Number(player), action };
        });
    }
    callWasm('hash');
    const hash = dec.decode(outBytes());
    return {
      tick: Number(wasm.next_tick(ptr)),
      hash,
      save,
      argsBytes: currentArgs,
      seed: currentSeed.toString(),
      holding,
    };
  },

  async adopt({ save, argsBytes, seed, allowRestart = true, stillHeld = [] }) {
    if (argsBytes) currentArgs = new Uint8Array(argsBytes);
    if (seed !== undefined) currentSeed = BigInt(seed);
    const payload = packAdoptPayload(currentArgs, currentSeed, new Uint8Array(save));
    putBytes(payload);
    callWasm('adopt_staged', allowRestart ? 1 : 0);
    const adopted = JSON.parse(dec.decode(outBytes()));
    staged = true;
    held = true;

    callWasm('probe_fork');
    const probe = JSON.parse(dec.decode(outBytes()));

    await attachSurface();
    ensureLive();

    if (wasm.reconcile_actions) {
      const lines = stillHeld.map(item => `${item.player ?? 0}\t${item.action}`).join('\n');
      putBytes(enc.encode(lines));
      callWasm('reconcile_actions');
    }

    return {
      outcome: adopted.outcome,
      refusal: adopted.refusal,
      tick: adopted.tick,
      hash: adopted.hash,
      paused: probe.paused,
      ticksRun: probe.ticks_run,
      forkHash: probe.hash,
    };
  },

  async draw() {
    device?.hold?.(false);
    return drawOnce(1.0);
  },

  async show() {
    callWasm('commit_staged');
    staged = false;
    held = false;
    device?.hold?.(false);
    callWasm('clock', 2);
    scheduleTick();
    callWasm('hash');
    return { tick: Number(wasm.next_tick(ptr)), hash: dec.decode(outBytes()) };
  },

  async resume() {
    held = false;
    device?.hold?.(false);
    callWasm('clock', 2);
    scheduleTick();
    callWasm('hash');
    return { tick: Number(wasm.next_tick(ptr)), hash: dec.decode(outBytes()) };
  },

  async status() {
    callWasm('hash');
    return {
      generation,
      tick: Number(wasm.next_tick(ptr)),
      hash: dec.decode(outBytes()),
      surface: Boolean(device),
      held,
      staged,
    };
  },

  async forked() {
    callWasm('forked_save');
    return { save: new Uint8Array(outBytes()) };
  },

  async content({ bytes }) {
    if (!wasm.content) throw new Error('game does not declare supplied content');
    putBytes(new Uint8Array(bytes));
    callWasm('content');
    return { ok: true };
  },

  async state() {
    callWasm('state');
    return JSON.parse(dec.decode(outBytes()));
  },

  async input({ kind, at }) {
    if (held || staged || stopped || !wasm || !ptr) return { queued: false };
    wasm.stamp(ptr, Number.isFinite(at) ? at : performance.now());
    putBytes(wire.encode({ at: wasm.next_tick(ptr), player: 0, kind }, schema.input));
    callWasm('input');
    scheduleTick();
    return { queued: true };
  },

  async resize({ width, height, scale }) {
    canvasSize = [width, height, scale];
    if (!stopped && device && ptr) {
      callWasm('resize', 0, width, height, scale);
      await device.resize(0, ...pixels());
      ensureLive();
    }
    return { ok: true };
  },

  async end() {
    stopped = true;
    held = true;
    stopLoop();
    try {
      if (device) device.free();
      else rawDevice?.destroy?.();
    } catch {}
    device = null;
    rawDevice = null;
    if (wasm && ptr) {
      try {
        wasm.session_free(ptr);
      } catch {}
      ptr = 0;
    }
    return { ended: true };
  },
};

self.onmessage = ({ data }) => {
  const { id, op, payload = {} } = data;
  enqueueWork(async () => {
    try {
      const fn = handlers[op];
      if (!fn) throw new Error(`unknown O14 op: ${op}`);
      const result = await fn(payload);
      const transfer = result?.save instanceof Uint8Array ? [result.save.buffer] : [];
      postMessage({ id, ok: true, result }, transfer);
    } catch (err) {
      postMessage({ id, ok: false, error: String(err?.message ?? err) });
    }
  });
};
