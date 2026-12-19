import { beforeAll, describe, expect, test } from 'bun:test';
import { engine } from '../src/motion-runtime.js';
import { publishGestures } from './support/browser.mjs';

let wasmBytes;
beforeAll(() => {
  ({wasmBytes} = publishGestures());
}, 60_000);

function makeFakeElement(id) {
  return {
    id,
    style: { cssText: '', touchAction: 'auto', translate: '0px 0px' },
    isConnected: true,
    listeners: new Map(),
    addEventListener(t, fn) { this.listeners.set(t, fn); },
    removeEventListener(t, fn) { if (this.listeners.get(t) === fn) this.listeners.delete(t); },
    dispatch(e) { this.listeners.get(e.type)?.(e); },
  };
}

describe('Real exact-web-motion WASM + web/src/motion-runtime.js E2E (LLP 1215.001 / 1215.002 / 1241 D4)', () => {
  test('executes real Rust WASM detent sheet, haptic, spring lowering, swipe, and visibility wiring', async () => {
    const animateOps = [];
    const sheet = makeFakeElement('sheet-7');
    const card = makeFakeElement('card-8');
    const views = new Map([[7, sheet], [8, card]]);
    const idMap = new Map([[sheet, 7], [card, 8]]);

    let translateWhenSpringAnimated = null;
    const prevFiles = globalThis.__files;
    globalThis.__files = (name) => (name === 'motion.wasm' ? wasmBytes : null);
    let mo;
    try {
      let nowMs = 0;
      mo = await engine({
        clock: { agent: true, get now() { return nowMs; } },
        wall: () => nowMs,
        views,
        viewId: (el) => idMap.get(el),
        controller: {
          animate: (op) => {
            if (op.id === 7 && op.values && op.values.length > 0) {
              translateWhenSpringAnimated = sheet.style.translate;
            }
            animateOps.push(op);
          },
          retire: () => {},
          destroy: () => {},
        },
        say: (msg) => { throw new Error(`unexpected motion error: ${msg}`); },
      });

      mo.observe(7, ['0px 0px', 1, 0, 1, 'translate -exact-spring(180, 12, 1)', null]);
      mo.flush();

      const lifecycle = [];
      const haptics = [];
      const presents = [];
      const detentCommits = [];
      sheet.$detentrelease = (target, velocity) => detentCommits.push([target, velocity]);
      const detach = mo.gesture(sheet, 'detents(translate, 0, 300, 600, resistance=0.2)', {
        onEvent: (ev) => lifecycle.push(ev),
        onHaptic: (ev) => haptics.push(ev),
        onPresent: (ev) => presents.push(ev),
      });
      expect(typeof detach).toBe('function');
      expect(mo.gesture(sheet, 'detents(translate, 0, 300, 600, resistance=0.2)')).toBe(detach);
      expect(sheet.style.touchAction).toBe('pan-x pinch-zoom');

      nowMs = 0;
      sheet.dispatch({ type: 'pointerdown', pointerId: 1, clientX: 50, clientY: 0, timeStamp: 0 });
      nowMs = 10;
      sheet.dispatch({ type: 'pointermove', pointerId: 1, clientX: 50, clientY: 16, timeStamp: 10 });
      nowMs = 40;
      sheet.dispatch({ type: 'pointermove', pointerId: 1, clientX: 50, clientY: 330, timeStamp: 40 });

      expect(lifecycle.some((e) => e.kind === 'began')).toBe(true);
      expect(presents.length).toBeGreaterThanOrEqual(2);
      expect(sheet.style.translate).not.toBe('0px 0px');
      expect(haptics.length).toBe(1);
      expect(haptics[0].kind).toBe('selection');

      nowMs = 60;
      sheet.dispatch({ type: 'pointerup', pointerId: 1, clientX: 50, clientY: 330, timeStamp: 60 });

      const ended = lifecycle.find((e) => e.kind === 'ended');
      expect(ended).toBeDefined();
      expect(ended.committedTarget[1]).toBe(600);
      expect(sheet.style.translate).toBe('0px 600px');
      expect(translateWhenSpringAnimated).toBe('0px 600px');
      expect(detentCommits.length).toBe(1);
      expect(detentCommits[0][0]).toBe(600);

      let swipeFired = 0;
      card.$swipe = () => { swipeFired += 1; };
      mo.observe(8, ['0px 0px', 1, 0, 1, 'translate -exact-spring(180, 12, 1)', null]);
      mo.flush();
      mo.swipe(card);
      expect(card.style.touchAction).toBe('pan-y pinch-zoom');
      // Starting inside the 20px leading edge yields to system back.
      nowMs = 100;
      card.dispatch({ type: 'pointerdown', pointerId: 2, clientX: 10, clientY: 50, timeStamp: 100 });
      nowMs = 115;
      card.dispatch({ type: 'pointermove', pointerId: 2, clientX: 25, clientY: 50, timeStamp: 115 });
      nowMs = 130;
      card.dispatch({ type: 'pointermove', pointerId: 2, clientX: 140, clientY: 50, timeStamp: 130 });
      nowMs = 145;
      card.dispatch({ type: 'pointerup', pointerId: 2, clientX: 140, clientY: 50, timeStamp: 145 });
      expect(swipeFired).toBe(0);
      // Starting past 20px recognizes & fires swipe.
      nowMs = 200;
      card.dispatch({ type: 'pointerdown', pointerId: 3, clientX: 40, clientY: 50, timeStamp: 200 });
      nowMs = 215;
      card.dispatch({ type: 'pointermove', pointerId: 3, clientX: 55, clientY: 50, timeStamp: 215 });
      nowMs = 230;
      card.dispatch({ type: 'pointermove', pointerId: 3, clientX: 170, clientY: 50, timeStamp: 230 });
      nowMs = 245;
      card.dispatch({ type: 'pointerup', pointerId: 3, clientX: 170, clientY: 50, timeStamp: 245 });
      expect(swipeFired).toBe(1);
      // Disabled element refuses commit dispatch (P13 guard).
      card.closest = (sel) => (sel === '[disabled]' ? card : null);
      nowMs = 300;
      card.dispatch({ type: 'pointerdown', pointerId: 4, clientX: 40, clientY: 50, timeStamp: 300 });
      nowMs = 315;
      card.dispatch({ type: 'pointermove', pointerId: 4, clientX: 55, clientY: 50, timeStamp: 315 });
      nowMs = 330;
      card.dispatch({ type: 'pointermove', pointerId: 4, clientX: 170, clientY: 50, timeStamp: 330 });
      nowMs = 345;
      card.dispatch({ type: 'pointerup', pointerId: 4, clientX: 170, clientY: 50, timeStamp: 345 });
      expect(swipeFired).toBe(1);
      card.closest = undefined;

      mo.setVisible(7, false);
      mo.setStill(true);
      mo.gone(7);
      expect(sheet.style.touchAction).toBe('auto');
      expect(sheet.listeners.size).toBe(0);
      mo.gone(8);
      expect(card.style.touchAction).toBe('auto');
      expect(card.listeners.size).toBe(0);
    } finally {
      mo?.close?.();
      globalThis.__files = prevFiles;
    }
  }, 60_000);
});

test('percentage translate springs settle in the untransformed border box', async () => {
  const previous = globalThis.__files;
  globalThis.__files = () => wasmBytes;
  try {
    const values = ['20px', '10%', '0px 50%'];
    const views = new Map(values.map((_, i) => [i + 1, { offsetWidth: 200, offsetHeight: 40 }]));
    const ops = [];
    const motion = await engine({
      views,
      clock: { agent: true, now: 0 },
      controller: { animate: op => ops.push(op) },
    });
    const spring = 'translate -exact-spring(300, 20, 1)';
    for (const [i, initial] of values.entries()) {
      motion.observe(i + 1, [initial, 1, 0, 1, spring]);
      motion.observe(i + 1, ['0px', 1, 0, 1, spring]);
    }
    motion.flush();
    expect(ops).toHaveLength(3);
    expect(ops[0].duration).toBeGreaterThan(0);
    expect(ops.map(op => op.duration)).toEqual(Array(3).fill(ops[0].duration));
  } finally {
    if (previous === undefined) delete globalThis.__files;
    else globalThis.__files = previous;
  }
});

async function translationFrames(cases) {
  const previous = globalThis.__files;
  globalThis.__files = () => wasmBytes;
  const views = new Map();
  const samples = [];
  let motion;
  try {
    motion = await engine({ views, clock: { agent: true, now: 0 } });
    for (const [i, [from, to, velocity, fn = '-exact-spring']] of cases.entries()) {
      const id = i + 1;
      views.set(id, {
        offsetWidth: 200, offsetHeight: 40,
        animate(frames, { duration }) {
          samples[i] = { frames: frames.map(frame => frame.translate), duration };
          return { cancel() {} };
        },
      });
      const transition = `translate ${fn}(300, 20, 1)`;
      motion.observe(id, [from, 1, 0, 1, transition]);
      motion.observe(id, [to, 1, 0, 1, transition, velocity]);
    }
    motion.flush();
    return samples;
  } finally {
    motion?.close?.();
    if (previous === undefined) delete globalThis.__files;
    else globalThis.__files = previous;
  }
}

test('the default player preserves percentages on both axes and on mixed frames', async () => {
  const [relative, mixed] = await translationFrames([['10% 50%', '0px'], ['20px', '-15%']]);
  expect(relative.frames[0]).toBe('10% 50%');
  expect(relative.frames.at(-1)).toBe('0px 0px');
  expect(mixed.frames[0]).toBe('20px 0px');
  expect(mixed.frames[1]).toMatch(/^calc\([\d.]+px - [\d.]+%\) 0px$/);
  expect(mixed.frames.at(-1)).toBe('-15% 0px');
});

test('spring velocity requires two CSS numbers', async () => {
  const [rest, dot, exp, fraction, whole] = await translationFrames(
    [null, '5. 0', '5.e1 0', '+.5e1 0', '5 0'].map(v => ['20px', '0px', v])
  );
  expect(dot).toEqual(rest);
  expect(exp).toEqual(rest);
  expect(fraction).toEqual(whole);
  expect(fraction.frames[1]).not.toEqual(rest.frames[1]);
});

test('the spring function is case insensitive when measuring a percentage', async () => {
  const [lower, upper] = await translationFrames([['10%', '0px'], ['10%', '0px', null, '-EXACT-SPRING']]);
  expect(upper.duration).toBe(lower.duration);
});
