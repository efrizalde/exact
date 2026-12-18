import { readFile } from 'node:fs/promises';
import { pageSeams } from '../pages.mjs';
import { compile, turns } from './lifecycle-cases.mjs';

export const sources = { host: await readFile('game/web/host.mjs', 'utf8'), worker: await readFile('game/web/worker.mjs', 'utf8') };
const flags = { LOOKS: false, SOUND: false, ASSETS: false, MARKS: false, EMBED: false, GAMEPAD: false, OS_TEXT: false };

/** An event target whose listeners a case calls in order, as the page dispatches. */
function target(extra = {}) {
  const map = new Map(), capturing = new Set();
  return Object.assign({
    addEventListener(type, fn, options) {
      if (options?.signal?.aborted) return;
      const set = map.get(type) ?? map.set(type, new Set()).get(type);
      set.add(fn);
      if (options?.capture) capturing.add(fn);
      options?.signal?.addEventListener('abort', () => set.delete(fn), { once: true });
    },
    /** Calls this target's listeners of one phase with an event already made: the capturing ones, the others, or with no phase all. */
    deliver(type, event, capture) {
      for (const fn of [...(map.get(type) ?? [])]) if (capture === undefined || capturing.has(fn) === capture) fn(event);
    },
    removeEventListener(type, fn) { map.get(type)?.delete(fn); },
    contains(other) { return other === this || other?.parent === this; },
    dispatch(type, fields = {}) {
      const event = { target: this, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, ...fields };
      for (const fn of [...(map.get(type) ?? [])]) fn(event);
      return event;
    },
  }, extra);
}

/** An event on `child` as a browser routes it past the window: the window's capturing listeners, the child's own, then the window's others unless a listener stopped propagation. */
export function route(win, child, type, fields = {}) {
  const event = { target: child, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; }, stopPropagation() { this.stopped = true; }, ...fields };
  win.deliver(type, event, true);
  if (!event.stopped) child.deliver(type, event);
  if (!event.stopped) win.deliver(type, event, false);
  return event;
}

/** A page's element: the canvas or a button inside the world, as `closest` finds it. */
export const element = (tag, parent) => target({ parent, tag, isContentEditable: false, closest: selector => selector.split(', ').includes(tag) ? {} : null });

/**
 * A device page's host (or with `devices` false a keys page's), built as `game/web/pages.mjs` builds one, with `mutate` applied to its source (a seed). The worker
 * boundary checks that posted messages can be cloned. Cases can connect the compiled worker or use a reply double.
 */
export async function devicePage({ keys, touch, virtual = false, now, actions = ['act'], startText = '{}', pointerLock = false, wheel = pointerLock, bridge = false, mutate = source => source, keyTarget, connect, held = true, ratio = 1, devices = true, gamepad = false, browser = {} } = {}) {
  const built = { './host.mjs': sources.host, './worker.mjs': sources.worker };
  pageSeams(built, devices ? { name: 'devices', devices, pointerLock, wheel, gamepad, touch: virtual, startText } : { name: 'keys', keys, startText: '{}' });
  const win = target(browser), doc = target({ hidden: false, querySelector: () => null }), sent = [], errors = [];
  const canvas = element('canvas');
  doc.activeElement = canvas;
  doc.hasFocus = () => !!doc.activeElement;
  Object.assign(canvas, { focus() {}, setPointerCapture() {}, dataset: {}, getBoundingClientRect: () => ({ left: 10, top: 20, width: 800, height: 600 }), transferControlToOffscreen: () => ({}) });
  let pauses = 0, grants = 0, worker, reason;
  canvas.requestPointerLock = () => { grants++; doc.pointerLockElement = canvas; doc.dispatch('pointerlockchange'); };
  doc.exitPointerLock = () => { doc.pointerLockElement = null; doc.dispatch('pointerlockchange'); };
  class Worker {
    constructor() { worker = this; this.port = connect?.(built, data => this.onmessage({data})); }
    postMessage(data) {
      structuredClone({ ...data, canvas: undefined });
      sent.push(data);
      if (this.port) return this.port.env.onmessage({data});
      queueMicrotask(() => this.onmessage({ data: { type: 'reply', id: data.id, result: data.type === 'start' ? {wantsPointer:true} : data.type === 'rebind' ? false : {}, error: '' } }));
    }
    terminate() { this.terminated = true; }
  }
  const env = { ...flags, messagesIn:{topic:"U8"}, encodedSize:() => 1, encode:() => [1], BRIDGE: bridge, GAMEPAD: gamepad, Worker, window: win, document: doc, navigator: {}, devicePixelRatio: ratio, performance: browser.performance ?? performance, actions,
    record: (type, data) => ({ type, ...data }), console: { error() {} }, ResizeObserver: class { observe() {} disconnect() {} }, matchMedia: () => target() };
  if (now) env.performance = { timeOrigin: performance.timeOrigin, now };
  const open = compile(mutate(built['./host.mjs']), env, 'open');
  const game = await open(canvas, { held, onError: error => errors.push(error), ...(touch ? {touch} : {}), ...(pointerLock ? {onPointerLockLost: why => { pauses++; reason = why; }} : {}), ...(keyTarget ? { keyTarget: keyTarget(canvas) } : {}) });
  await turns();
  const events = () => sent.filter(m => m.type === 'device').map(({event:{world: _, ...event}}) => event);
  return { game, canvas, win, doc, worker, reason: () => reason, sent, errors, events, pauses: () => pauses, grants: () => grants, clear: () => { sent.length = 0; } };
}

// A pointer's event: `button` is the one that changed (none for a move, which a chord's change still is), `buttons` what it holds.
export const pointer = (id, buttons, at = [100, 50], changed = 0) => ({ pointerId: id, buttons, button: changed, clientX: at[0], clientY: at[1] });
