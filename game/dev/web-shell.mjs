// Development-only browser shell for whole-instance game reload
// (LLP 1183.009 O6, O8, O11, O12, O14, O15; LLP 1229 D4 Slice 3).
// Stacks each generation's presentation <canvas> over the author's <canvas> from generation 0
// onward so transferControlToOffscreen() is never called on the author's <canvas>.

const WARM_BUDGET_MS = 10_000;
const HOLD_BUDGET_MS = 2_000;

/** Thin RPC client over one `web-worker.mjs` instance with timeout enforcement. */
export function createWorkerClient(workerUrl) {
  const worker = new Worker(workerUrl, { type: 'module' });
  let seq = 0;
  const pending = new Map();
  let onFailure = null;

  worker.onmessage = ({ data }) => {
    if (data?.type === 'failure') {
      onFailure?.(data.error);
      return;
    }
    const entry = pending.get(data.id);
    if (!entry) return;
    pending.delete(data.id);
    clearTimeout(entry.timer);
    if (data.ok) entry.resolve(data.result);
    else entry.reject(new Error(data.error || 'worker call failed'));
  };
  const rejectPending = message => {
    for (const entry of pending.values()) {
      clearTimeout(entry.timer);
      entry.reject(new Error(message));
    }
    pending.clear();
  };
  worker.onerror = ev => {
    const message = ev?.message || 'worker crashed';
    rejectPending(message);
    onFailure?.(message);
  };

  const call = (op, payload = {}, { timeoutMs = 5_000, transfer = [] } = {}) =>
    new Promise((resolve, reject) => {
      const id = ++seq;
      const timer = setTimeout(() => {
        pending.delete(id);
        reject(new Error(`${op} timed out after ${timeoutMs} ms`));
      }, timeoutMs);
      pending.set(id, { resolve, reject, timer });
      worker.postMessage({ id, op, payload }, transfer);
    });

  return {
    call,
    setOnFailure(fn) {
      onFailure = fn;
    },
    terminate() {
      rejectPending('worker terminated');
      worker.terminate();
    },
  };
}

/**
 * Pure input-queue reconciler for keys pressed/released during the O8 hold window (`O12`, Law 6):
 * a key pressed and released inside the hold gives neither event; a key still down stays held.
 */
export function compactHoldQueue(events) {
  const out = [];
  const pressedAt = new Map();
  for (const ev of events) {
    const action = ev.kind[0];
    if (ev.kind.name === 'Pressed') {
      pressedAt.set(action, out.length);
      out.push(ev);
    } else if (ev.kind.name === 'Released' && pressedAt.has(action)) {
      out[pressedAt.get(action)] = null;
      pressedAt.delete(action);
    } else {
      out.push(ev);
    }
  }
  return out.filter(Boolean);
}

// EventSource acknowledges receipt before a worker warms. Deduplicate inside the
// queue so a reconnect retries a failed swap even if the first attempt is still running.
export function createReloadQueue() {
  let serial = Promise.resolve();
  let applied;
  return (fn, eventId) => {
    const next = serial.then(async () => {
      if (eventId && eventId === applied) return;
      const result = await fn();
      if (eventId && result.ok) applied = eventId;
      return result;
    });
    serial = next.catch(() => {});
    return next;
  };
}

/** Stacks presentation canvases over the author's canvas, which keeps focus and input. */
export function mountReloadShell(authorCanvas, options, { keyMap, defaultArgs }, bind) {
  // The shared focus-out check requires a DOM container.
  if (options.keyTarget === window) options = { ...options, keyTarget: document };
  const workerUrl = '/dev/web-worker.mjs';
  const ready = Promise.withResolvers();
  const parent = authorCanvas.parentElement;
  const wrapper = document.createElement('div');
  wrapper.dataset.exactReloadWrapper = 'true';
  wrapper.style.position = 'relative';
  wrapper.style.display = 'inline-block';
  const focused = document.activeElement === authorCanvas;
  parent.insertBefore(wrapper, authorCanvas);
  wrapper.appendChild(authorCanvas);
  if (focused) authorCanvas.focus({ preventScroll: true });

  const statusBar = document.createElement('div');
  statusBar.dataset.exactReloadStatus = 'true';
  statusBar.style.fontFamily = 'ui-monospace, SFMono-Regular, Menlo, monospace';
  statusBar.style.fontSize = '12px';
  statusBar.style.padding = '6px 8px';
  statusBar.style.whiteSpace = 'pre-wrap';
  statusBar.style.opacity = '0.85';
  wrapper.insertAdjacentElement('afterend', statusBar);

  let lastStatus = '';
  const setStatus = text => {
    lastStatus = text;
    statusBar.textContent = text;
  };

  let active = null;
  let kept = null; // { genInfo, carried }
  let hold;
  let closed = false;
  const heldCodes = new Set();
  const contacts = new Map();
  const buttons = new Set();
  const events = [];
  const enqueue = createReloadQueue();

  const record = ev => {
    events.push(ev);
    return ev;
  };

  const makePresentationCanvas = gen => {
    const c = document.createElement('canvas');
    c.dataset.exactReloadGen = String(gen);
    c.style.position = 'absolute';
    c.style.inset = '0';
    c.style.width = '100%';
    c.style.height = '100%';
    c.style.pointerEvents = 'none';
    c.style.visibility = 'hidden';
    wrapper.appendChild(c);
    return c;
  };

  const stillHeldActions = () => {
    const actions = new Set(buttons);
    for (const code of heldCodes) actions.add(keyMap[code]);
    return Array.from(actions, action => ({ player: 0, action }));
  };

  const failure = error => {
    if (closed) return;
    setStatus(String(error));
    options.onError?.(String(error));
  };
  const request = async (op, payload) => {
    if (closed) throw new Error('session closed; fix: open a new game');
    if (hold) hold.events.push(payload);
    else if (active) await active.client.call(op, payload);
  };
  const send = kind => request('input', { kind, at: performance.now() });
  const action = (name, down) => {
    if (closed) return Promise.reject(new Error('session closed; fix: open a new game'));
    if (!down && !buttons.has(name)) return Promise.resolve();
    if (!active.actions?.includes(name)) throw new Error(`unknown action ${name}; fix: declare the action in the schema`);
    if (buttons.has(name) === down) return Promise.resolve();
    if (down) buttons.add(name);
    else buttons.delete(name);
    if ([...heldCodes].some(code => keyMap[code] === name)) return Promise.resolve();
    return send({ name: down ? 'Pressed' : 'Released', 0: name });
  };
  const handle = {
    state: async () => {
      if (closed) throw new Error('session closed; fix: open a new game');
      return active.client.call('state');
    },
    press: name => action(name, true),
    release: name => action(name, false),
    close: () => shell.close(),
  };
  function resumeInput(swapped) {
    if (!hold) return;
    const queued = hold;
    hold = null;
    // Adoption already cancelled the saved contact. Keep only a new stroke
    // that began inside the hold. On refusal the old worker still owns both.
    let cancelled = swapped && queued.contact;
    for (const event of compactHoldQueue(queued.events)) {
      if (cancelled && event.kind.name === 'Pointer') {
        const phase = event.kind[0].phase.name;
        if (phase === 'Move') continue;
        cancelled = false;
        if (phase !== 'Down') continue;
      }
      request('input', event).catch(failure);
    }
    if (cancelled) {
      for (const id of contacts.keys()) {
        if (authorCanvas.hasPointerCapture(id)) authorCanvas.releasePointerCapture(id);
      }
      contacts.clear();
    }
  }

  function watchInput(bridge) {
    const controller = new AbortController();
    const listen = (target, type, handler) =>
      target.addEventListener(type, handler, { signal: controller.signal });
    bind({
      canvas: authorCanvas, options, keys: keyMap, BRIDGE: bridge,
      held: heldCodes, contacts, buttons, listen, request, failure,
    });
    return controller;
  }

  let bridge = !!options.keyTarget;
  let listeners = watchInput(bridge);
  function show(genInfo, { client, canvas, warmed }) {
    if (closed) throw new Error('shell closed');
    const next = !!(warmed.actions || options.keyTarget);
    if (bridge !== next) {
      listeners.abort();
      listeners = watchInput(next);
      bridge = next;
    }
    // Retire a removed button as a physical release. A key alias may have
    // changed while the old button still suppressed its edges.
    for (const name of buttons) if (!warmed.actions?.includes(name)) action(name, false);
    const old = active;
    active = { gen: genInfo.gen, genInfo, client, canvas, actions: warmed.actions };
    client.setOnFailure(error => {
      if (active?.client === client) failure(error);
    });
    canvas.style.visibility = 'visible';
    if (old) {
      old.canvas.remove();
      old.client.call('end').catch(() => {}).finally(() => old.client.terminate());
    } else {
      // Startup may span a failed build. Only live holds cross the first draw.
      for (const { action } of stillHeldActions()) send({ name: 'Pressed', 0: action }).catch(failure);
      for (const pointer of contacts.values()) {
        send({ name: 'Pointer', 0: { ...pointer, phase: { name: 'Down' } } }).catch(failure);
      }
    }
    ready.resolve(handle);
    resumeInput(true);
  }

  authorCanvas.tabIndex = authorCanvas.tabIndex < 0 ? 0 : authorCanvas.tabIndex;

  async function warmCandidate(genInfo) {
    const canvas = makePresentationCanvas(genInfo.gen);
    const offscreen = canvas.transferControlToOffscreen();
    const client = createWorkerClient(workerUrl);
    const rect = authorCanvas.getBoundingClientRect();
    const width = rect.width || authorCanvas.width || 640;
    const height = rect.height || authorCanvas.height || 360;
    const scale = Math.min(devicePixelRatio || 1, options.maxPixelRatio ?? Infinity) * (options.renderScale ?? 1);
    try {
      const warmed = await client.call(
        'warm',
        {
          gen: genInfo.gen,
          wasmUrl: genInfo.wasmUrl,
          schemaUrl: genInfo.schemaUrl,
          wireUrl: '/dev/wire.mjs',
          ringUrl: '/dev/ring/ring.mjs',
          repliesUrl: '/dev/ring/shared/replies.mjs',
          defaultArgs: genInfo.defaultArgs ?? defaultArgs,
          canvas: offscreen,
          width,
          height,
          scale,
        },
        { timeoutMs: WARM_BUDGET_MS, transfer: [offscreen] },
      );
      return { ok: true, canvas, client, warmed };
    } catch (err) {
      client.terminate();
      canvas.remove();
      return { ok: false, error: err.message };
    }
  }

  // Generation changes, rollback and restart share one hold and one handoff.
  // Back uses the kept save. Restart keeps the current save but starts at zero.
  async function applyGenerationNow(genInfo, command = 'reload') {
    if (closed) return record({ ok: false, outcome: 'refused', error: 'shell closed' });
    if (!genInfo) {
      const error = command === 'back' ? 'no kept generation' : 'no active generation';
      return record({ ok: false, outcome: 'refused', error });
    }
    const old = active;
    // A first failure belongs on the loading page. A failed edit leaves the
    // working page alone and reports only in the editor.
    const report = old ? setStatus : failure;
    const { gen } = genInfo;
    if (command === 'reload' && genInfo.digest && old?.genInfo.digest === genInfo.digest) {
      setStatus(`gen ${old.gen} kept (inputs unchanged)`);
      return { ok: true, gen: old.gen, outcome: 'unchanged' };
    }
    const started = performance.now();
    const cand = await warmCandidate(genInfo);
    if (!cand.ok) {
      const stage = command === 'reload' ? 'warm' : command + '-warm';
      if (!closed) report(`gen ${gen} abandoned (warm): ${cand.error}`);
      return record({ ok: false, gen, stage, error: cand.error });
    }
    const { canvas, client, warmed } = cand;
    const budget = { timeoutMs: HOLD_BUDGET_MS };
    const rewind = command === 'back';
    const levels = stillHeldActions();
    const holdStart = performance.now();
    try {
      if (closed) throw new Error('shell closed');
      let carried;
      if (old) {
        hold = { events: [], contact: contacts.size !== 0 };
        if (!rewind) await old.client.call('hold', {}, budget);
        carried = rewind ? kept.carried : await old.client.call('carry', {}, budget);
      } else if (genInfo.pageDigest) {
        const handoff = history.state?.__exactPageReload;
        if (handoff) {
          history.replaceState(handoff.state, '');
          if (handoff.digest === genInfo.digest) kept = handoff.kept;
        }
        carried = kept?.carried;
      }
      let result;
      if (!carried || command === 'restart') {
        const initial = await client.call('start', {}, budget);
        result = { ...initial, outcome: old ? 'restarted' : 'started' };
      } else {
        const { save, argsBytes, seed } = carried;
        const adopted = await client.call('adopt', {
          save, argsBytes, seed,
          allowRestart: !rewind && genInfo.allowRestart !== false,
          stillHeld: levels,
        }, budget);
        const drawn = await client.call('draw', {}, budget);
        if (!rewind && performance.now() - holdStart > HOLD_BUDGET_MS) {
          throw new Error(`hold exceeded ${HOLD_BUDGET_MS} ms budget`);
        }
        await client.call('show', {}, budget);
        result = { ...adopted, ...drawn };
        if (rewind) result.outcome = 'rolled-back';
      }
      show(genInfo, cand);
      if (old && !rewind) kept = { genInfo: old.genInfo, carried };
      const holdMs = Math.round(performance.now() - holdStart);
      const elapsed = old ? `hold ${holdMs}` : Math.round(performance.now() - started);
      const why = result.refusal || (result.paused && 'paused: no tick ran');
      const label = why ? `${result.outcome} (${why})` : result.outcome;
      setStatus(`gen ${gen} ${label} at tick ${result.tick} (${elapsed} ms)`);
      return record({ ok: true, gen, ...result, surface: warmed.surface, holdMs });
    } catch (err) {
      client.terminate();
      canvas.remove();
      if (old && !closed) {
        if (!rewind) await old.client.call('resume', {}, budget).catch(failure);
        resumeInput(false);
      }
      const stage = command === 'reload' ? (old ? 'adopt' : 'start') : command;
      if (!closed) report(`gen ${gen} abandoned (${stage}): ${err.message}${old ? ' (kept gen ' + old.gen + ')' : ''}`);
      return record({ ok: false, gen, stage, error: err.message });
    }
  }

  const sse = new EventSource('/dev/reload/stream');
  const onGeneration = ev => enqueue(async () => {
    const next = JSON.parse(ev.data);
    const refresh = active && next.pageDigest !== active.genInfo.pageDigest;
    const result = await applyGenerationNow(next);
    if (refresh && result.ok) {
      // Only a fresh document re-evaluates the author's entire import graph.
      // Carry the same save through this tab's reload after the candidate draws.
      try {
        const state = { digest: next.digest, kept, state: history.state };
        history.replaceState({ __exactPageReload: state }, '');
        location.reload();
      } catch (error) {
        setStatus(`Page refresh failed: ${error.message}. Reload the page to see the new files.`);
      }
    }
    return result;
  }, ev.lastEventId);
  const onDiagnostic = ev => enqueue(() => {
    if (!closed) statusBar.textContent = JSON.parse(ev.data).message ?? lastStatus;
  });
  sse.addEventListener('generation', onGeneration);
  sse.addEventListener('diagnostic', onDiagnostic);

  const shell = {
    get canvas() { return closed ? null : authorCanvas; },
    ready: ready.promise,
    applyGeneration: genInfo => enqueue(() => applyGenerationNow(genInfo)),
    back: () => enqueue(() => applyGenerationNow(kept?.genInfo, 'back')),
    restart: () => enqueue(() => applyGenerationNow(active?.genInfo, 'restart')),
    events,
    status: () => (!closed && active ? active.client.call('status') : Promise.resolve(null)),
    activeGen: () => (closed ? null : (active?.gen ?? null)),
    close() {
      if (closed) return;
      closed = true;
      hold = null;
      heldCodes.clear();
      buttons.clear();
      contacts.clear();
      listeners.abort();
      ready.reject(new Error('session closed; fix: open a new game'));
      sse.removeEventListener('generation', onGeneration);
      sse.removeEventListener('diagnostic', onDiagnostic);
      sse.close();
      active?.client?.terminate();
      active?.canvas?.remove();
      active = null;
      statusBar.remove();
      wrapper.replaceWith(authorCanvas);
    },
  };
  return shell;
}
