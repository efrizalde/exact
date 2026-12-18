import { record } from './record.mjs';
/* BRIDGE_IMPORTS */
/** Owns page input and size; all world and device work belongs to the worker. */
export async function open(canvas, options = {}) {
  MARKS && performance.mark('start.open');
  const fail = text => { throw Error(text); };
  if (options === null || typeof options !== 'object' || Array.isArray(options)) fail('invalid options; fix: pass an options object');
  const checkScale = (max, factor) => { if (typeof max !== 'number' || typeof factor !== 'number' || !(max > 0) || !Number.isFinite(factor) || !(factor > 0) || factor > 4 || !(max * factor > 0)) fail(`invalid renderScale (${factor}, max ${max}); fix: pass renderScale in (0, 4] and maxPixelRatio > 0`); return { max, factor }; };
  const scaled = checkScale(options.maxPixelRatio === undefined ? Infinity : options.maxPixelRatio, options.renderScale === undefined ? 1 : options.renderScale);
  const url = new URL('./worker.mjs', import.meta.url).href, early = document.querySelector('script[data-worker]');
  let worker = early?.worker; if (early) { early.end?.(); delete early.worker; }
  if (worker?.url !== url) { worker?.terminate(); worker = new Worker(url, { type: 'module' }); }
  const pending = new Map(), held = new Set(), contacts = new Map(), abort = new AbortController();
  const buttons = BRIDGE && new Set();
  const sends = BRIDGE && new Map();
  let capacity;
  const releaseSend = id => {
    if (!sends.delete(id) || !capacity) return;
    if (!failed && !closing && !options.signal?.aborted) capacity.resolve();
    capacity = undefined;
  };
  let sequence = 0, failed = false, suspended = false, facts, media, closing, onFrame;
  const mountClose = EMBED && { ready: false };
  const report = reason => options.onError ? options.onError(reason) : console.error(reason);
  const request = (type, data = {}, transfer = []) => new Promise((resolve, reject) => {
    if (closing && type !== 'stop') return reject(Error('session closed; fix: open a new game'));
    if (EMBED && (mountClose.retired || (options.signal?.aborted && !['stop', 'publishedAck'].includes(type)))) return reject(Error('mount cancelled; fix: mount a world before posting'));
    const id = ++sequence, message = record(type, { id, ...data });
    if (EMBED && type === 'stop') mountClose.stop = id;
    pending.set(id, { resolve, reject, ...(BRIDGE ? { type, message: data.kind?.name === 'Message' } : {}) }); worker.postMessage(message, transfer);
  });
  const failure = (reason, acknowledge, fatal = false) => {
    if ((EMBED && options.signal?.aborted) || reason?.reported || (fatal && failed)) return;
    if (fatal) failed = true;
    try { for (const p of pending.values()) p.reject(Object.assign(Error(reason), { reported: fatal })); pending.clear(); }
    finally { acknowledge?.(); }
    report(reason);
  };
  worker.onmessage = ({ data }) => {
    // Between close and termination only the matching stop reply is live.
    if (EMBED && (mountClose.retired || (mountClose.stop && (data?.type !== 'reply' || data.id !== mountClose.stop)))) return;
    try { data = record(data.type, data); } catch (error) { failure(String(error)); return; }
    if (FRAME_RATE && data.type === 'frameStats') return closing || failed || onFrame?.(data.value);
    if (BRIDGE && data.type === 'inputTaken') return sends.forEach((_, id) => id <= data.through && releaseSend(id));
    if (BRIDGE && data.type === 'published') {
      try {
        const packet = []; let complete = false;
        for (const row of decode(Uint8Array.from(data.bytes), bridgeWire)) {
          if (row.kind === 5) { complete = true; continue; }
          if (row.kind === 2) { report(`lost ${decode(Uint8Array.from(row.payload), 'U64')} message deliveries; fix: read messages every frame`); continue; }
          if (row.kind === 4) { const payload = Uint8Array.from(row.payload), view = new DataView(payload.buffer, payload.byteOffset); const field = new TextDecoder().decode(payload.subarray(9)); if (payload[0] === 3) { report(`${row.name}.${field} is outside ±(2^53 - 1); fix: publish a safe integer`); continue; } const units = ['bytes', 'items', 'valid bytes'][payload[0]]; report(`${row.name}: field ${field} has ${view.getUint32(1, true)} ${units}, over its limit of ${view.getUint32(5, true)}; fix: publish a value within its declared capacity`); continue; }
          const shapes = row.kind === 1 ? messagesOut : publications, callback = row.kind === 1 ? options.onMessage : options.onPublish;
          if (!Object.hasOwn(shapes, row.name)) throw Error(`unknown ${row.name}; fix: export its shape`);
          const value = row.kind === 3 ? null : decode(Uint8Array.from(row.payload), shapes[row.name]);
          if (EMBED && options.onPacket && row.kind !== 1) packet.push([row.name, value, row.kind === 3]); else callback?.(row.name, value);
        }
        if (EMBED && options.onPacket) return options.onPacket(packet, () => request('publishedAck', { history: data.history }).catch(failure), { history: data.history, complete });
      } catch (error) { return failure(String(error), () => request('publishedAck', { history: data.history }).catch(failure)); }
      return request('publishedAck', { history: data.history }).catch(failure);
    }
    if (data.type === 'failure') failure(data.error, undefined, true);
    const p = pending.get(data.id); if (!p) return;
    pending.delete(data.id); if (data.error) p.reject(Error(data.error)); else p.resolve(data.result);
    if (BRIDGE && !(EMBED && options.onPacket) && data.error && p.message) report(data.error);
  };
  worker.onerror = event => { event.preventDefault(); failure(`${event.message}; fix: reload the game`, undefined, true); };
  const listen = (target, name, fn) => target.addEventListener(name, fn, { signal: abort.signal });
  // The worker is suspended while its caller suspends it or the page is hidden: each posts the union, not its own part.
  const resting = () => suspended || document.hidden;
  // Listen until audio starts so a refused resume can retry. Escape and touch down do not activate the page.
  const served = SOUND && new AbortController(), gate = SOUND && { gestured: !!navigator.userActivation?.hasBeenActive, wake: null, closed: false, heard: null, serve: () => served.abort() };
  if (SOUND && !gate.gestured) for (const name of ['pointerdown', 'pointerup', 'keydown']) window.addEventListener(name, event => event.key === 'Escape' || (name === 'pointerdown' && event.pointerType === 'touch') || (gate.gestured = true, gate.wake?.()), { signal: AbortSignal.any([abort.signal, served.signal]) });
  if (EMBED) {
    const cancelled = () => {
      SOUND && (gate.closed = true); abort.abort();
      SOUND && gate.heard?.close(); mountClose.storeClose?.();
      if (mountClose.ready) { observer.disconnect(); media.removeEventListener('change', ratioChanged); }
      const retire = () => {
        if (mountClose.retired) return;
        mountClose.retired = true;
        clearTimeout(timer);
        worker.terminate();
        const error = Error('session closed; fix: open a new game');
        for (const call of pending.values()) call.reject(error);
        pending.clear();
      };
      const timer = setTimeout(retire, 250);
      request('stop').then(retire, retire);
    };
    options.signal?.addEventListener('abort', cancelled, { once: true });
    if (options.signal?.aborted) { cancelled(); throw Error('mount cancelled'); }
  }
  const editing = target => target.isContentEditable || target.closest?.('input, textarea, select');
  const outside = event => event.defaultPrevented || editing(event.target) || (['Space', 'Enter'].includes(event.code) && event.target.closest?.('button, a[href]'));
  PAGE_KEYS_SETUP
  /* PAGE_KEYS */
  const postInput = (kind, e) => request('input', { kind, at: Number.isFinite(e?.timeStamp) ? e.timeStamp : performance.now() }).catch(failure);
  const cancel = (id, e) => { const pointer = contacts.get(id); if (!pointer) return; contacts.delete(id); postInput({ name: 'Pointer', 0: { ...pointer, phase: { name: 'Cancel' } } }, e); };
  const release = e => { for (const id of contacts.keys()) cancel(id, e); for (const action of new Set(BRIDGE ? [...held].map(code => keys[code]).concat([...buttons]) : [...held].map(code => keys[code]))) postInput({ name: 'Released', 0: action }, e); held.clear(); BRIDGE && buttons.clear(); };
  listen(BRIDGE ? options.keyTarget ?? canvas : canvas, 'keydown', event => {
    if (BRIDGE && outside(event)) return;
    const action = keys[event.code]; if (!action) return; event.preventDefault();
    if (!event.repeat && !held.has(event.code)) { const already = [...held].some(code => keys[code] === action); held.add(event.code); if (BRIDGE) { if (buttons.has(action)) return; } if (!already) postInput({ name: 'Pressed', 0: action }, event); }
  });
  const releaseKey = (code, e) => {
    const action = keys[code];
    if (held.delete(code) && ![...held].some(c => keys[c] === action) && (!BRIDGE || !buttons.has(action))) postInput({ name: 'Released', 0: action }, e);
  };
  listen(BRIDGE ? options.keyTarget ?? canvas : canvas, 'keyup', e => { if (held.has(e.code)) { e.preventDefault(); releaseKey(e.code, e); } });
  if (BRIDGE) listen(options.keyTarget ?? canvas, 'focusin', e => { if (editing(e.target)) for (const code of held) releaseKey(code, e); });
  if (BRIDGE) listen(options.keyTarget ?? canvas, 'focusout', event => { if (!(options.keyTarget ?? canvas).contains(event.relatedTarget)) release(event); }); else listen(canvas, 'blur', release); listen(window, 'blur', release);
  listen(canvas, 'lostpointercapture', e => cancel(e.pointerId, e));
  for (const [event, phase] of [['pointerdown', 'Down'], ['pointermove', 'Move'], ['pointerup', 'Up'], ['pointercancel', 'Cancel']]) listen(canvas, event, e => {
    if (contacts.size && !contacts.has(e.pointerId)) return;
    if (event === 'pointerdown') { canvas.focus(); canvas.setPointerCapture(e.pointerId); }
    if (['Up', 'Cancel'].includes(phase) && !contacts.has(e.pointerId)) return;
    const box = canvas.getBoundingClientRect();
    const pointer = { position: [Math.round((e.clientX - box.left) * 64), Math.round((e.clientY - box.top) * 64)],
      view_size: [Math.round(box.width * 64), Math.round(box.height * 64)], view: 0, phase: { name: phase }, ray: null };
    if (phase === 'Down' || (phase === 'Move' && contacts.has(e.pointerId))) contacts.set(e.pointerId, pointer);
    if (['Up', 'Cancel'].includes(phase)) contacts.delete(e.pointerId);
    postInput({ name: 'Pointer', 0: pointer }, e);
  });
  /* PAGE_KEYS_END */
  const size = (s = scaled) => { const box = canvas.getBoundingClientRect(); return { width: box.width, height: box.height, ratio: Math.min(devicePixelRatio, s.max) * s.factor }; };
  const { onError: _, ...workerOptions } = options;
  delete workerOptions.maxPixelRatio; delete workerOptions.renderScale;
  if (BRIDGE) { delete workerOptions.onPublish; delete workerOptions.onMessage; delete workerOptions.keyTarget; workerOptions.bridge = [!!(options.onPublish || (EMBED && options.onPacket)), !!options.onMessage, !!(EMBED && options.onPacket)]; }
  if (EMBED) { delete workerOptions.onPacket; delete workerOptions.signal; delete workerOptions.keyTarget; }
  workerOptions.origin = performance.timeOrigin;
  /* PAGE_STORE_OPTIONS */
  const starting = new Promise(start => { facts = size(); const offscreen = canvas.transferControlToOffscreen(); start(request('start', { canvas: offscreen, facts, options: workerOptions }, [offscreen])); });
  if (worker.failed) worker.onerror(worker.failed);
  const started = await starting.catch(error => { if (EMBED && options.signal?.aborted) throw error; abort.abort(); worker.terminate(); throw error; });
  if (EMBED && options.signal?.aborted) throw Error('mount cancelled');
  if (EMBED && !BRIDGE) options.onPacket?.([], () => {}, { history: 1, complete: true });
  MARKS && performance.mark('start.started');
  /* PAGE_STORE_STARTED */
  if (ASSETS) Object.assign(canvas.dataset, { first: started.first, uploads: started.uploads });
  /* PAGE_DEVICES_GAMEPAD */
  let resizing = false;
  const resized = () => {
    if (resizing || closing || (EMBED && options.signal?.aborted)) return;
    const next = size(); if (JSON.stringify(next) === JSON.stringify(facts) || !next.width || !next.height) return;
    facts = next; request('resize', { facts: next }).catch(failure);
  };
  let scaling = Promise.resolve();
  const rescale = (next = {}) => {
    const run = async () => {
      if (closing || (EMBED && options.signal?.aborted)) fail('session closed; fix: open a new game');
      if (next === null || typeof next !== 'object' || Array.isArray(next)) fail('invalid options; fix: pass { maxPixelRatio, renderScale }');
      if (!Object.keys(next).length) return { maxPixelRatio: scaled.max, renderScale: scaled.factor, ratio: facts.ratio };
      const chosen = checkScale(next.maxPixelRatio === undefined ? scaled.max : next.maxPixelRatio, next.renderScale === undefined ? scaled.factor : next.renderScale), nextFacts = size(chosen);
      if (!nextFacts.width || !nextFacts.height) fail('zero canvas size; fix: size canvas before renderScale');
      // Remeasure layout at the accepted density even when the worker refuses a change.
      resizing = true;
      try {
        if (JSON.stringify(nextFacts) !== JSON.stringify(facts)) await request('resize', { facts: nextFacts });
        facts = nextFacts;
        Object.assign(scaled, chosen);
      } finally {
        resizing = false;
        resized();
      }
      return { maxPixelRatio: scaled.max, renderScale: scaled.factor, ratio: facts.ratio };
    };
    const pendingScale = scaling.then(run, run); scaling = pendingScale.catch(() => {}); return pendingScale;
  };
  const observer = new ResizeObserver(resized); observer.observe(canvas);
  const ratioChanged = () => {
    media?.removeEventListener('change', ratioChanged); media = matchMedia(`(resolution: ${devicePixelRatio}dppx)`);
    media.addEventListener('change', ratioChanged); resized();
  }; ratioChanged(); EMBED && (mountClose.ready = true);
  listen(window, 'pagehide', e => { if (!e.persisted) { abort.abort(); worker.postMessage(record('stop', { id: 0 })); } });
  listen(document, 'visibilitychange', () => { if (document.hidden) release(); request('suspend', { value: resting() }).catch(failure); });
  if (document.hidden || workerOptions.hidden) await request('suspend', { value: document.hidden });
  const action = BRIDGE && ((name, down) => {
    if (closing) return Promise.reject(Error('session closed; fix: open a new game'));
    if (!actions.includes(name)) throw Error(`unknown action ${name}; fix: declare the action in the schema`);
    const changed = down ? !buttons.has(name) && buttons.add(name) : buttons.delete(name);
    return !changed || [...held].some(c => keys[c] === name) ? Promise.resolve() : request('input', { kind: { name: down ? 'Pressed' : 'Released', 0: name }, at: performance.now() });
  });
  const game = {
    ...(BRIDGE ? {
      press: name => action(name, true), release: name => action(name, false),
      send: (topic, value) => {
        if (closing) return Promise.reject(Error('session closed; fix: open a new game'));
        const refusal = (message, limit) => Object.assign(Error(`${topic}: ${message}`), { topic }, limit
          ? { code: 'game.input-capacity', limit, ready: (capacity ??= Promise.withResolvers()).promise }
          : { code: 'game.invalid-input' });
        if (!Object.hasOwn(messagesIn, topic)) throw refusal('unknown topic; fix: declare its shape');
        if (sends.size >= 64) throw refusal('64 messages wait for a tick; fix: wait for a tick', 'messages');
        const available = 65536 - [...sends.values()].reduce((a, b) => a + b, 0);
        let payload, size;
        try {
          size = encodedSize(value, messagesIn[topic], 65536);
          if (size <= available) payload = [...encode(value, messagesIn[topic])];
        } catch (error) {
          throw refusal(error instanceof TypeError ? `${error.message}; fix: use the declared message shape` : String(error?.message ?? error));
        }
        if (size > available) throw refusal('payload budget for this tick; fix: wait for a tick', 'bytes');
        const id = sequence + 1;
        sends.set(id, size);
        return request('input', { kind: { name: 'Message', 0: { topic, payload } }, at: performance.now() }).catch(error => { releaseSend(id); throw error; });
      },
    } : {}),
    ...(LOOKS ? { looks: bytes => request('looks', { bytes: [...bytes] }) } : {}),
    ...(FRAME_RATE ? { onFrame(listener) {
      if (listener !== null && typeof listener !== 'function') fail('invalid frame listener; fix: pass a function or null');
      onFrame = listener;
      return request('watchFrames', { value: !!listener });
    } } : {}),
    firstFrame: performance.now(),
    advance: n => request('advance', { n }), draw: phase => request('draw', { phase }),
    clock: value => { SOUND && sound?.then(s => s?.clock(value === 'held')); return request('clock', { value }); },
    suspend: value => { suspended = !!value; if (value) release(); SOUND && sound?.then(s => s?.suspend(value)); return request('suspend', { value: resting() }); },
    state: () => request('state'), save: () => request('save')/* PAGE_SAVE */, load: bytes => request('load', { bytes }),
    /* PAGE_STORE_API */
    /* PAGE_DEVICES_API */
    barrier: () => request('barrier'), renderScale: rescale,
    // Test control seam.
    close: () => {
      if (closing) return closing;
      SOUND && (gate.closed = true); abort.abort(); observer.disconnect(); media.removeEventListener('change', ratioChanged);
      return closing = Promise.resolve().then(async () => {
        try {
          const ending = [request('stop')];
          SOUND && ending.push(gate.heard?.close());
          const results = await Promise.allSettled(ending), failed = results.find(r => r.status === 'rejected');
          if (failed) throw failed.reason;
        }
        finally { worker.terminate(); for (const p of pending.values()) p.reject(Error('session closed; fix: open a new game')); pending.clear(); /* PAGE_STORE_CLOSE */ }
      });
    },
  };
  const sound = SOUND && started.sound ? import('./sound.mjs').then(m => gate.closed ? null : gate.heard = m.page(request, listen, !!options.held, gate, game.settings?.()), error => void (gate.closed || report(`the game's sound did not load (${error.message})\x3b fix: serve sound.mjs beside host.mjs, then reload the game`))) : null;
  const saveVolume = SOUND && game.volume;
  if (SOUND && sound) game.volume = (name, level) => Promise.all([sound, !gate.closed && saveVolume?.(name, level)]).then(([s]) => s ? s.volume(name, level) : saveVolume && !gate.closed ? undefined : fail('sound unavailable or closed\x3b fix: reopen the game'));
  return game;
}
