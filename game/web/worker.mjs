import { decodeRefusal, readSidecar } from './refusal.mjs';
import { bindEncoder, encodeWire, gpuTimestamps, recordedFrame, webGpuDeviceDescriptor } from './ring/ring.mjs';
import { decodeReplies } from './ring/shared/replies.mjs';
import { decodeReport, encode } from './wire.mjs';
import { record } from './record.mjs';
import { input, argumentsShape, tickRate, seed } from './schema.mjs';
/* BRIDGE_IMPORTS */
export function serve() {
let wasm, pointer, device, submitFrame, raw, refusals, names, startRefusal, held = true, suspended = false, failed = false;
let meter, callback, submission = 0n, heard, pendingLooks, looksReady = false;
let stopped = false, recovering = false, repaint = false, bridgeHistory = 0, losses = 0, originDelta = 0;
/* WARMUP */ let warmed; /* WARMUP_END */
const lifetime = new AbortController();
const current = () => { if (stopped || failed) throw Error('session stopped or failed; fix: open a new game'); };
const wait = work => {
  let cancel;
  return new Promise((resolve, reject) => {
    cancel = () => reject(Error('session stopped; fix: open a new game'));
    lifetime.signal.addEventListener('abort', cancel, { once: true });
    if (stopped) cancel();
    Promise.resolve(work).then(resolve, reject);
  }).finally(() => lifetime.signal.removeEventListener('abort', cancel)).then(value => { current(); return value; });
};
let bridge, bridgeBusy = false, inputCount = 0, inputBytes = 0, inputThrough = { id: 0, at: 0n };
const publish = () => {
  if (!BRIDGE || !bridge || stopped) return;
  const history = Number(wasm.bridge_history(pointer, bridge));
  if (history !== bridgeHistory) { bridgeHistory = history; bridgeBusy = false; }
  if (bridgeBusy) return;
  invoke('bridge_take', bridge); const bytes = [...output()];
  if (bytes.length > 4) { bridgeBusy = true; postMessage(record('published', { bytes, history })); }
};
const levels = BRIDGE && new Set();
let chain = Promise.resolve();
const ask = async (allowFallback, foundAdapter) => {
  current();
  if (!navigator.gpu) throw Error('WebGPU unavailable; fix: enable WebGPU in a secure browser');
  const adapter = foundAdapter ?? await navigator.gpu.requestAdapter(); current();
  if (!adapter || (adapter.info.isFallbackAdapter && !allowFallback)) throw Object.assign(Error('hardware adapter required; fix: enable hardware WebGPU or explicitly allow fallback'), { adapter });
  const desc = webGpuDeviceDescriptor(adapter, gpuTimestamps ? ['texture-compression-astc', 'texture-compression-bc', 'timestamp-query', 'indirect-first-instance'] : ['texture-compression-astc', 'texture-compression-bc', 'indirect-first-instance']);
  const found = await adapter.requestDevice(desc); if (stopped) found.destroy(); current(); raw = found; return found;
};
let asked = ask(false), compiled = WebAssembly.compileStreaming(fetch(new URL('./fixture.wasm', import.meta.url), { signal: lifetime.signal }));
asked.catch(() => {}); compiled.catch(() => {});
const output = () => new Uint8Array(wasm.memory.buffer, wasm.output(pointer), wasm.output_len(pointer));
const table = () => refusals ??= readSidecar(new URL('./refusals.json', import.meta.url), lifetime.signal)
  .then(rows => rows instanceof Object ? rows : (refusals = undefined, null));
const nameTable = () => names ??= readSidecar(new URL('./names.json', import.meta.url), lifetime.signal)
  .then(rows => rows instanceof Object ? rows : (names = undefined, null));
async function sentence(bytes) {
  const text = new TextDecoder().decode(bytes), typed = bytes[0] === 0;
  if (!typed && !/^E\d{4}$/.test(text)) return text;
  const code = typed ? text.slice(1, 6) : text, rows = await table();
  try {
    const sidecar = typed ? await nameTable() : {}, found = typed ? decodeRefusal(bytes, rows, sidecar) : typeof rows[code].template === 'string' && `${code}: ${rows[code].template}`;
    if (typeof found === 'string') return found;
  } catch {}
  return `${code}: the refusal table could not be read; fix: reload the page`;
}
const refused = (prefix = '') => {
  const length = wasm.panic_len();
  const start = length ? wasm.panic_message() : wasm.message(pointer);
  return Object.assign(Error(prefix), { bytes: new Uint8Array(wasm.memory.buffer, start, length || wasm.message_len(pointer)).slice() });
};
let poison;
const poisoned = () => poison ??= refused('poisoned session: ');
const describe = async error => error?.bytes ? (error.described ??= sentence(error.bytes).then(text => Error(error.message + text))) : error;
const invoke = (name, ...args) => {
  current();
  if (failed || wasm.panicked(pointer)) throw poisoned();
  try { if (wasm[name](pointer, ...args) !== 0) throw refused(); }
  catch (error) { if (wasm.panicked(pointer)) throw poisoned(); throw error; }
  if (BRIDGE && ['load', 'restore', 'rewind'].includes(name)) reconcile();
};
const read = name => { invoke(name); return JSON.parse(new TextDecoder().decode(output())); };
const state = () => { const s = read('state'); if (s.game.x_bits !== undefined) { const b = new ArrayBuffer(4), v = new DataView(b); v.setUint32(0, s.game.x_bits, true); s.game.x = v.getFloat32(0, true); delete s.game.x_bits; } return { ...s, ...s.game }; };
const put = bytes => {
  current();
  if (wasm.panicked(pointer)) throw poisoned();
  const ptr = wasm.allocate(pointer, bytes.length); if (!ptr) throw refused();
  new Uint8Array(wasm.memory.buffer, ptr, bytes.length).set(bytes);
};
const reconcile = BRIDGE && (() => {
  invoke('bridge_holding'); const world = decode(output(), { seq: input }), saved = new Set();
  if (inputCount) postMessage(record('inputTaken', { through: inputThrough.id })); inputCount = inputBytes = 0; inputThrough.at = 0n;
  for (const event of world) { const kind = event.kind; if (event.player === 0) { if (kind.name === 'Pressed') saved.add(kind[0]); if (kind.name === 'Released') saved.delete(kind[0]); } if (kind.name === 'Message') { inputCount++; inputBytes += kind[0].payload.length; inputThrough.at = event.at > inputThrough.at ? event.at : inputThrough.at; } }
  if (GAMEPAD) return;
  for (const name of new Set([...saved, ...levels])) if (saved.has(name) !== levels.has(name)) { put(encode({ at: wasm.next_tick(pointer), player: 0, kind: { name: levels.has(name) ? 'Pressed' : 'Released', 0: name } }, input)); invoke('input'); }
});
let lastNow, pacedNow = 0, locked;
const pace = now => {
  if (typeof tickRate !== 'number') return now;
  const step = 1000 / tickRate;
  if (lastNow !== undefined && Math.abs(now - lastNow - step) <= 2 && Math.abs(pacedNow + step - now) <= 2) {
    pacedNow += step + (locked ? 0 : 0.001); locked = true;
  } else { pacedNow = now; locked = false; }
  return lastNow = now, pacedNow;
};
const stopCallback = () => { meter?.reset(); lastNow = undefined; locked = false; if (callback !== undefined) cancelAnimationFrame(callback); callback = undefined; };
const fail = async error => {
  if (failed || stopped) return; failed = true; stopCallback();
  if (!stopped && pointer && wasm?.panicked(pointer)) error = poisoned();
  error = await describe(error); if (stopped) return; console.error(error); postMessage(record('failure', { error: String(error) }));
};
const enqueue = fn => { chain = chain.then(fn).catch(fail); };
let fullDrain = true, watching = false;
const pollReplies = () => {
  current();
  const rawReplies = device.poll(), replies = decodeReplies(rawReplies);
  OS_TEXT && rawReplies instanceof Uint8Array && wasm?.replies && (put(rawReplies), invoke('replies'));
  if (replies.some(r => r.body.name === 'DeviceLost')) { recovering = true; return null; }
  for (const r of replies) if (['Refused', 'Fault'].includes(r.body.name)) throw Error(r.body.reason ?? r.body.refusal.reason);
  meter?.read(replies);
  return replies;
};
const drain = async (full = fullDrain) => {
  fullDrain = true;
  while (device.pending()) {
    const replies = pollReplies(); if (!replies) return false;
    if (!full && replies.some(r => r.body.name === 'Committed')) {
      if (device.pending() && !watching) { watching = true; device.settled().then(() => { watching = false; if (!stopped && !failed && !recovering && device.pending()) try { pollReplies(); } catch (error) { fail(error); } }, () => { watching = false; }); }
      return true;
    }
    if (device.pending()) await wait(device.settled());
  }
  return true;
};
const ran = n => { SOUND && heard?.take(); if (BRIDGE && n && inputCount && wasm.next_tick(pointer) > inputThrough.at) { postMessage(record('inputTaken', { through: inputThrough.id })); inputCount = inputBytes = 0; } };
const pixels = () => { const o = output(), v = new DataView(o.buffer, o.byteOffset, 8); return [v.getUint32(0, true), v.getUint32(4, true)]; };
const away = /* PAGE_AWAY */ null;
// After show, load or recovery the first usable turn admits the whole absence before ticking.
let wall = 0, attending = false, waking = false;
const attend = () => { if (away && attending && !suspended && !waking) wall = Math.max(wall, Date.now()); };
const tellAway = () => {
  if (!away || !waking) return;
  const now = Math.max(wall, Date.now());
  while (wall < now) {
    const span = Math.min(now - wall, away.most);
    put(encode({ at: wasm.next_tick(pointer), player: 0, kind: { name: 'Message', 0: { topic: away.topic, payload: [...encode(BigInt(span), 'U64')] } } }, input));
    invoke('input'); wall += span;
  }
  waking = false;
};
const usable = () => { current(); tellAway(); attend(); };
const advance = n => { invoke('advance', BigInt(n)); ran(n); };
const turn = () => { const o = output(), v = new DataView(o.buffer, o.byteOffset, o.byteLength); return { draw: o[0] & 1, rest: o[0] & 2, phase: v.getFloat32(1, true), ticks: v.getUint32(5, true) }; };
async function draw(phase, inspect = true) {
  current(); repaint = true; if (suspended) return;
  if (recovering) await recover();
  current(); if (recovering) return;
  if (away && attending) usable();
  try { submitFrame(++submission, 0, phase); }
  catch (error) { if (/device lost/.test(error.message)) { recovering = true; return; } throw error; }
  const digest = inspect ? [...new Uint8Array(await crypto.subtle.digest('SHA-256', recordedFrame(output(), wasm.output_arena_len(pointer))))].map(b => b.toString(16).padStart(2, '0')).join('') : null;
  fullDrain = inspect; current(); if (!await drain()) return;
  current(); repaint = false; losses = 0;
  /* WARMUP */
  if (!held && !suspended && warmed !== device.generation()) {
    invoke('pipeline_hints');
    device.prewarm(output());
    warmed = device.generation();
  }
  /* WARMUP_END */
  BRIDGE && publish();
  if (!inspect) return true;
  invoke('report', 0, phase); const report = decodeReport(output()), s = state();
  return { digest, report, hash: s.hash, state: s };
}
const schedule = () => {
  if ((away || !held || repaint) && !suspended && !failed && !stopped && !recovering && callback === undefined) callback = requestAnimationFrame(now => {
    callback = undefined; now = pace(now); enqueue(() => live(now));
  });
};
async function live(now) {
  if ((!away && held && !repaint) || suspended || failed || (stopped || recovering)) return;
  if (away) usable();
  if (held) {
    if (!away || repaint) await draw(1, false);
    if (away) schedule();
    return;
  }
  invoke('live', now); const turned = turn();
  if (turned.ticks) ran(turned.ticks);
  if (turned.draw || repaint) await draw(repaint ? 1 : turned.phase, false);
  else if (BRIDGE) publish();
  if (away || !turned.rest) schedule();
}
const wake = () => { lastNow = undefined; locked = false; invoke('clock', 2); schedule(); };
const retry = () => { if (++losses >= 5) throw Error('the device was lost five times with no frame shown between; fix: reload the page'); };
async function arrive(attach, show) {
  for (;;) {
    current();
    try {
      if (attach) { await wait(attach()); attach = null; }
      if (!show || await show()) return;
    } catch (error) { if (!/device lost/.test(error.message)) throw error; }
    retry();
    device.poll(); await wait(device.recover()); recovering = false; invoke('rebuild', device.generation());
  }
}
async function recover() {
  if (!recovering || suspended || (held && !repaint) || failed || stopped) return;
  if (away && attending) waking = true;
  try {
    if (ASSETS) await (await wait(import('./assets.mjs'))).arrive(null, null);
    else { retry(); device.poll(); await wait(device.recover()); invoke('rebuild', device.generation()); }
  } catch (error) { if (!error.retry) throw error; enqueue(recover); return; }
  current(); recovering = false; repaint = true; if (away && attending) waking = true; watchLoss(); wake();
}
function watchLoss() {
  const generation = device.generation();
  device.lost().then(() => {
    if (stopped || failed || generation !== device.generation()) return;
    recovering = true; if (away && attending) waking = true; stopCallback(); enqueue(recover);
  }).catch(fail);
}
const stop = () => {
  if (stopped) return;
  stopped = true; lifetime.abort(); stopCallback();
  if (device) device.free(); else raw?.destroy();
  if (pointer) { wasm.session_free(pointer); pointer = 0; }
};
// Test worker seam.
async function dispatch(data) {
  current();
  if (LOOKS && data.type === 'looks') { put(Uint8Array.from(data.bytes)); invoke('looks'); await draw(1, false); return; }
  switch (data.type) {
    case 'start': {
      if (wasm) throw Error('session exists; fix: start a fresh worker');
      const { canvas, facts, options } = data;
      originDelta = Number.isFinite(options.origin) && Number.isFinite(performance.timeOrigin) ? options.origin - performance.timeOrigin : 0;
      MARKS && performance.mark('start.start');
      const request = () => ask(options.allowFallback).catch(error => { error.retry = true; throw error; });
      const first = asked?.catch(error => options.allowFallback ? ask(true, error.adapter) : Promise.reject(error));
      const earlyWasm = compiled; asked = compiled = null; first?.catch(() => {});
      let binding, answered;
      try {
        const module = await wait(earlyWasm)
          .catch(error => { throw Error(`the game's module did not compile (${error.message}); fix: serve the game's wasm beside its worker, as application/wasm`); });
        MARKS && performance.mark('start.compiled');
        answered = await wait(first ?? ask(options.allowFallback));
        const osImports = OS_TEXT && (await wait(import('./os-text.mjs'))).createOsTextImports(() => wasm?.memory);
        binding = bindEncoder(answered, module, { request, refused, ...(OS_TEXT ? { imports: osImports } : {}) });
      } catch (error) { first?.then(d => d.destroy(), () => {}); answered?.destroy(); throw error; }
      MARKS && performance.mark('start.device');
      ({ wasm, pointer, device, draw: submitFrame } = binding);
      device.hold(true);
      wasm.set_capabilities?.(pointer, device.capabilities());
      const args = encode(PAGE_START, argumentsShape);
      const bytes = new Uint8Array(args.length + 8); bytes.set(args); new DataView(bytes.buffer).setBigUint64(args.length, seed, true);
      const assets = ASSETS && await wait(import('./assets.mjs'));
      if (ASSETS) await assets.make({ wasm, pointer, put, invoke, output, device, decodeReplies, current, retry, signal: lifetime.signal, wait }, bytes); else { put(bytes); invoke('make'); }
      /* PAGE_DEVICES_INSTALL */
      current();
      if (LOOKS) {
        if (!pendingLooks) {
          const part = await wait(fetch(new URL('./looks', import.meta.url), { signal: lifetime.signal }));
          if (!part.ok) throw Error('look part unavailable; fix: serve looks beside the worker');
          const bytes = new Uint8Array(await wait(part.arrayBuffer())); pendingLooks ??= bytes;
        }
        put(Uint8Array.from(pendingLooks)); invoke('looks'); pendingLooks = undefined; looksReady = true;
      }
      /* PAGE_STORE_RESTORE */
      if (away) { const saved = startRefusal ? null : options.stored?.resume, mark = saved?.wall ?? saved?.page?.at; wall = Number.isSafeInteger(mark) && mark >= 0 ? mark : Date.now(); }
      const sound = SOUND && await wait(import('./sound-worker.mjs'));
      SOUND && current();
      SOUND && (heard = sound.worker(wasm, pointer, tickRate));
      if (BRIDGE && options.bridge?.some(Boolean)) { bridge = wasm.bridge_new(pointer, options.bridge[0]); if (options.bridge[1]) invoke('messages_attach', bridge); }
      if (EMBED && bridge && options.bridge[2]) for (const name of OMITTED_PUBLICATIONS) { put(encode(name, 'Str')); invoke('bridge_omit', bridge); }
      MARKS && performance.mark('start.made');
      invoke('attach', 0, facts.width, facts.height, facts.ratio); [canvas.width, canvas.height] = pixels();
      const arrived = ASSETS ? await assets.arrive(() => device.attach(0, canvas), () => draw(1)) : await arrive(() => device.attach(0, canvas), null);
      MARKS && performance.mark('start.attached');
      current(); held = options.held ?? false; device.hold(held); const shown = ASSETS ? arrived : await arrive(null, () => draw(1, false)); recovering = false;
      if (away) { suspended = true; attending = true; device.hold(true); }
      watchLoss(); wake();
      MARKS && performance.mark('start.drawn');
      return { ...state(), ...(ASSETS ? { first: shown.digest, uploads: shown.uploads } : {}), ...(startRefusal ? { storeError: String(await describe(startRefusal)) } : {}), ...(SOUND ? { sound: true } : {}) };
    }
    case 'input':
      if (BRIDGE && data.kind.name === 'Message') { const { topic, payload } = data.kind[0]; try { if (!Object.hasOwn(messagesIn, topic) || !Array.isArray(payload)) throw Error('declare its shape'); if (inputCount >= 64 || inputBytes + payload.length > 65536) throw Error('64 messages or 64 KiB wait for a tick'); decode(Uint8Array.from(payload), messagesIn[topic]); } catch (e) { throw Error(`${topic}: ${e.message}; fix: use the declared shape and wait for a tick`); } }
      if (Number.isFinite(data.at) && !held) wasm.stamp?.(pointer, data.at + originDelta); put(encode({ at: wasm.next_tick(pointer), player: 0, kind: data.kind }, input)); invoke('input'); if (BRIDGE) { if (data.kind.name === 'Pressed') levels.add(data.kind[0]); if (data.kind.name === 'Released') levels.delete(data.kind[0]); } if (BRIDGE && data.kind.name === 'Message') { inputCount++; inputBytes += data.kind[0].payload.length; inputThrough = { id: data.id, at: inputThrough.at > wasm.next_tick(pointer) ? inputThrough.at : wasm.next_tick(pointer) }; } schedule(); return;
    case 'advance':
      if (suspended) throw Error('session suspended; fix: resume before advancing');
      if (!held) throw Error('clock live; fix: hold it before explicit advance');
      if (!Number.isSafeInteger(data.n) || data.n < 0) throw Error('invalid tick count; fix: use a nonnegative integer');
      if (away) {
        waking = true; repaint ||= recovering;
        while (recovering) await recover();
        usable();
      }
      advance(data.n); return state();
    case 'draw': return draw(data.phase);
    case 'resize': {
      const { width, height, ratio } = data.facts;
      invoke('resize', 0, width, height, ratio); repaint ||= !held; await wait(device.resize(0, ...pixels()));
      if (!held && !suspended && !recovering) { await draw(1, false); wake(); } return;
    }
    case 'clock':
      stopCallback(); held = data.value === 'held'; device.hold(held || suspended); invoke('clock', 3); await recover(); schedule(); return state();
    case 'suspend':
      stopCallback();
      const returning = suspended && !data.value;
      if (away && returning) waking = true;
      suspended = data.value; device.hold(held || suspended); invoke('clock', 3);
      if (!suspended && recovering) await recover();
      schedule();
      return state();
    case 'state': return state();
    case 'save': invoke('save'); return away ? { bytes: [...output()], wall } : [...output()];
    case 'load':
      if (away && (!data.bytes || !Number.isSafeInteger(data.bytes.wall) || data.bytes.wall < 0 || !Array.isArray(data.bytes.bytes) || data.bytes.bytes.some(n => !Number.isInteger(n) || n < 0 || n > 255))) throw Error('a world needs its wall mark; fix: load the { bytes, wall } pair returned by save()');
      put(Uint8Array.from(away ? data.bytes.bytes : data.bytes)); invoke('load'); if (away) { wall = data.bytes.wall; waking = true; } SOUND && heard?.take(); if (BRIDGE) await draw(1, false); wake(); return state();
    /* PAGE_DEVICES_CASES */
    case 'barrier': return;
    // Test message seam.
    default:
      if (FRAME_RATE && data.type === 'watchFrames') {
        meter = data.value ? frameMeter(value => postMessage(record('frameStats', { value }))) : null;
        return;
      }
      if (BRIDGE && data.type === 'publishedAck') { if (data.history !== bridgeHistory) return; bridgeBusy = false; publish(); return; } if (SOUND && data.type === 'sound') return heard.message(data.value); throw Error('unknown message; fix: use the host control surface');
  }
}
onmessage = ({ data }) => {
  if (data.type === 'stop' || LOOKS && data.type === 'looks' && !looksReady) {
    try { record(data.type, data); if (LOOKS && data.type === 'looks') { current(); pendingLooks = data.bytes; } else stop(); postMessage(record('reply', { id: data.id, result: undefined, error: '' })); }
    catch (error) { postMessage(record('reply', { id: data.id, result: undefined, error: String(error) })); }
    return;
  }
  enqueue(async () => {
  try { data = record(data.type, data); postMessage(record('reply', { id: data.id, result: await dispatch(data), error: '' })); }
  catch (error) {
    if (!stopped && pointer && wasm?.panicked(pointer)) error = poisoned();
    error = await describe(error);
    if (!stopped && pointer && (losses >= 5 || wasm?.panicked(pointer))) await fail(error);
    postMessage(record('reply', { id: data.id, result: undefined, error: String(error) }));
  }
  });
};
}
if (typeof WorkerGlobalScope !== 'undefined' && self instanceof WorkerGlobalScope) serve(); export { bindEncoder, encodeWire, decodeReplies, decodeReport, encode, input, argumentsShape, seed };
