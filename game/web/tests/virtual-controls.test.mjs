import '../bun-pin.mjs';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { readFile } from 'node:fs/promises';
import { cargoArtifact } from '../../scripts/artifact.mjs';
import { optimizeWasm, ownCopy } from '../../scripts/optimizer.mjs';
import { deviceFeatures, games, readPage, withoutWarmup } from '../build.mjs';
import { compile, gameWorker } from './lifecycle-cases.mjs';
import { test } from 'bun:test';
import { devicePage, element, pointer, route } from './device-harness.mjs';

// Leave the left stick to the game's pointer reader. The other fingers
// can turn the camera and hold buttons, even over the stick.
function touch({ startX, dx, dy }) {
  if (startX < 200) return null;
  if (startX < 400) return { motion: [dx, dy] };
  return { actions: [startX < 600 ? 'act' : 'jump'] };
}

function finger(page, phase, id, x, y = 120, timeStamp) {
  page.canvas.dispatch(phase, { ...pointer(id, 1, [10 + x, 20 + y]), pointerType: 'touch', timeStamp });
}

async function contacts(mutate) {
  const page = await devicePage({ pointerLock: true, virtual: true, touch, mutate, bridge: true, actions: ['act', 'jump'] });
  try {
    const ids = [];
    page.canvas.setPointerCapture = id => ids.push(id);
    for (const [id, x] of [[1, 80], [2, 350], [3, 540], [4, 680], [5, 570]]) finger(page, 'pointerdown', id, x);
    finger(page, 'pointermove', 2, 150);
    finger(page, 'pointercancel', 3, 0);
    finger(page, 'lostpointercapture', 4, 0);
    finger(page, 'pointerup', 5, 0);
    assert.deepEqual(ids, [1, 2, 3, 4, 5], 'each finger owns its contact');
    assert.deepEqual(page.events().filter(e => e.name === 'Action').map(e => [e[0], e[1]]),
      [['act', true], ['jump', true], ['act', true], ['act', false], ['jump', false], ['act', false]], 'each finger releases once');
    assert.deepEqual(page.events().filter(e => e.name === 'VirtualMotion').map(e => e[0]), [[-200, 0]], 'motion follows the initial region');
    assert.equal(page.events().filter(e => e.name === 'Pointer').length, 1);
    assert.equal(page.grants(), 0);
  } finally { await page.game.close(); }
}

test('a stick, look and buttons capture and end independently', () => contacts());

test('mouse lock leaves mapped touches usable outside the canvas', async () => {
  const page = await devicePage({ pointerLock: true, virtual: true, touch });
  try {
    page.canvas.dispatch('click', { pointerType: 'mouse' });
    assert.equal(page.doc.pointerLockElement, page.canvas);
    page.canvas.setPointerCapture = () => { throw new DOMException('mouse locked', 'InvalidStateError'); };
    finger(page, 'pointerdown', 1, 550);
    finger(page, 'pointerdown', 2, 320);
    const outside = element('button');
    for (const [phase, id] of [['pointermove', 2], ['pointercancel', 1], ['pointerup', 2], ['pointermove', 2]])
      route(page.win, outside, phase, { ...pointer(id, 1, [420, 140]), pointerType: 'touch' });
    assert.deepEqual(page.events().filter(e => e.name === 'Action').map(e => e[1]), [true, false]);
    assert.deepEqual(page.events().filter(e => e.name === 'VirtualMotion').map(e => e[0]), [[90, 0]]);
  } finally { await page.game.close(); }
});

for (const [name, from, to, reason] of [
  ['one owner', 'if (options.touch && virtualTouch', 'if (owner === null && options.touch && virtualTouch', /each finger owns/],
  ['region drift', 'previous?.startX ?? x', 'x', /each finger releases|motion follows/],
  ['lost capture', 'phase > 1) contacts.delete(id)', 'phase === 2) contacts.delete(id)', /each finger releases/],
]) test('seeded: ' + name, async () => {
  await assert.rejects(contacts(source => {
    assert.equal(source.split(from).length, 2, 'seed has one target');
    return source.replace(from, to);
  }), reason);
});

// Use the game's exported schema and production Wasm. Only the browser, GPU
// and audio are absent. Read the world's held controls through its bridge.
test('Grey Box plays simultaneous contacts through the device worker and release Wasm', async () => {
  const description = await readPage(games.greybox.dir);
  const build = ['build', '--locked', '--manifest-path', 'game/Cargo.toml', '-p', description.package, '--example'];
  const file = await cargoArtifact([...build, 'virtual_controls', '--release', '--target', 'wasm32-unknown-unknown'],
    { name: 'virtual_controls', kind: 'example', extension: 'wasm' });
  const schema = await cargoArtifact([...build, 'schema'], { name: 'schema', kind: 'example', executable: true });
  const shapes = compile(execFileSync(schema, { encoding: 'utf8' }), {}, '({ input, argumentsShape, seed, tickRate, actions })');
  const wire = compile(await readFile('game/web/wire.mjs', 'utf8'), { BRIDGE: true }, '({ encode, decode })');
  const refusalSource = await readFile('game/web/refusal.mjs', 'utf8');
  const module = await WebAssembly.compile(await optimizeWasm(await ownCopy(file), false));
  const game = { description, shapes, wire, refusalSource, module };
  await play(game);
  for (const [from, to, reason] of [
    ["invoke('devices_pointer', ...event[0])", "if (event[0][4] !== 1) invoke('devices_pointer', ...event[0])", /player walked/],
    ["wasm.stamp?.(pointer, at); invoke('devices_virtual_motion'", "invoke('devices_virtual_motion'", /live placement/],
    ['actionTimes.set(name, at)', '', /delayed final release/],
    ['fingers > Number(down)', 'false', /another finger holds/],
    ['Math.max(time, focusAt)', 'time', /new touch follows focus/],
    ['actionTimes.set(name, at)', 'if (event[1]) actionTimes.set(name, at)', /held act through the first tick/],
    ['if (event.touch && event.world !== world) return;', '', /old world/],
    ['if (event.world !== world) return;', '', /old world/],
  ]) await assert.rejects(play(game, source => {
    assert.equal(source.split(from).length, 2, 'seed has one target');
    return source.replace(from, to);
  }), reason);
}, 600000);

async function play({ description, shapes, wire, refusalSource, module }, mutate = source => source) {
  const exports = new WebAssembly.Instance(module).exports;
  const stamps = [];
  const wasm = { ...exports, stamp(pointer, at) {
    stamps.push(at);
    exports.stamp(pointer, at);
  } };
  const { touch: virtual, pointerLock, wheel } = deviceFeatures(Object.keys(wasm));
  assert.equal(virtual, true, 'the page exports virtual motion');
  assert.equal(deviceFeatures(['devices_lock', 'devices_wheel']).touch, false);
  const pointer = wasm.session_new(1, 0n);
  let now = 100;
  const page = await devicePage({
    touch, virtual, pointerLock, wheel, actions: shapes.actions, now: () => now,
    bridge: true, devices: description.devices, startText: description.startText,
    connect(built, receive) {
      const worker = built['./worker.mjs'];
      const source = 'pipeline_hints' in wasm ? worker : withoutWarmup(worker);
      const port = gameWorker(mutate(source), { receive, refusalSource, sidecars: true, flags: { BRIDGE: true } });
      Object.assign(port.env, shapes, wire, { bindEncoder: () => ({ wasm, pointer, device: port.device, draw() {} }) });
      return port;
    },
  });
  const { game, canvas } = page;
  const controls = () => {
    assert.equal(wasm.bridge_holding(pointer), 0);
    const bytes = new Uint8Array(wasm.memory.buffer, wasm.output(pointer), wasm.output_len(pointer));
    const kinds = wire.decode(bytes, { seq: shapes.input }).map(e => e.kind);
    return {
      buttons: kinds.filter(k => k.name === 'Pressed').map(k => k[0]).sort(),
      stick: kinds.some(k => k.name === 'Pointer'),
      look: kinds.find(k => k.name === 'Axis' && k[0] === 'look')?.[1] ?? [0, 0],
    };
  };
  const held = async () => {
    await game.advance(1);
    return controls();
  };
  try {
    const down = (id, x) => finger(page, 'pointerdown', id, x);
    const move = (id, x, y) => finger(page, 'pointermove', id, x, y);
    const idle = { buttons: [], stick: false, look: [0, 0] };
    const save = await game.save();
    const walk = async drag => {
      down(1, 70);
      if (drag) move(1, 70, 24);
      await game.advance(6);
      finger(page, 'pointercancel', 1, 70);
      return (await game.advance(1)).hash;
    };
    const still = await walk(false);
    await game.load(save);
    assert.notEqual(await walk(true), still, 'the player walked after the stick moved');
    await game.load(save);
    const frame = async now => {
      const { frames } = page.worker.port;
      const [id, run] = frames.entries().next().value;
      frames.delete(id);
      run(now);
      return game.state();
    };
    await game.clock('live');
    await frame(100);
    finger(page, 'pointerdown', 2, 280, 120, 101);
    finger(page, 'pointermove', 2, 380, 120, 128);
    assert.equal((await frame(134)).tick, 2);
    assert.deepEqual(controls(), { ...idle, look: [0.25, 0] }, 'live placement consumes motion in the second tick');
    await game.clock('held');
    assert.deepEqual(await held(), idle);
    await game.load(save);
    await game.clock('live');
    now = 200;
    const earlier = now - 25;
    await game.press('act');
    finger(page, 'pointerdown', 3, 520, 120, earlier);
    await game.release('act');
    finger(page, 'pointerup', 3, 520, 120, earlier + 5);
    await game.clock('held');
    assert.deepEqual(await held(), idle, 'a delayed final release cannot sort before the shared press');
    await game.load(save);
    await game.clock('live');
    await frame(300);
    finger(page, 'pointerdown', 3, 520, 120, 301);
    now = 308;
    await game.press('act');
    now = 328;
    await game.release('act');
    finger(page, 'pointerup', 3, 520, 120, 312);
    await frame(334);
    assert.equal(stamps.at(-1), 328, 'the page held act through the first tick');
    assert.deepEqual(controls(), idle);
    finger(page, 'pointerdown', 3, 520, 120, 335);
    finger(page, 'pointerdown', 4, 510, 120, 336);
    finger(page, 'pointerup', 4, 510, 120, 338);
    finger(page, 'pointerup', 3, 520, 120, 337);
    await game.state();
    assert.equal(stamps.at(-1), 338, 'the later of two finger releases ends the hold');
    page.win.dispatch('blur', { timeStamp: 339 });
    canvas.dispatch('focusin', { timeStamp: 340 });
    finger(page, 'pointerdown', 3, 520, 120, 336);
    await game.clock('held');
    assert.deepEqual((await held()).buttons, ['act'], 'a new touch follows focus recovery');
    await game.press('act');
    finger(page, 'pointerup', 3, 520);
    assert.deepEqual((await held()).buttons, ['act']);
    await game.release('act');
    assert.deepEqual(await held(), idle);
    down(3, 520);
    assert.deepEqual(await held(), { ...idle, buttons: ['act'] });
    await game.clock('live');
    finger(page, 'pointercancel', 3, 520);
    await assert.rejects(game.load([]));
    await game.clock('held');
    assert.deepEqual(await held(), idle, 'a refused load keeps the queued release');
    await game.load(save);
    down(1, 70);
    move(1, 70, 24);
    down(2, 300);
    down(3, 520);
    down(4, 650);
    down(5, 510);
    down(6, 340);
    move(2, 318, 124.5);
    move(6, 333, 118.75);
    move(2, 318.004, 124.504);
    move(6, 333.004, 118.754);
    finger(page, 'pointercancel', 3, 0);
    finger(page, 'lostpointercapture', 6, 0);
    const both = { buttons: ['act', 'jump'], stick: true, look: [0, 0] };
    assert.deepEqual(await held(), { ...both, look: [11.015625, -3.265625].map(x => Math.fround(x * Math.fround(0.0025))) }, 'another finger holds act through cancellation');
    assert.deepEqual(await held(), both);
    canvas.dispatch('keydown', { code: 'KeyE' });
    finger(page, 'pointerup', 5, 0);
    finger(page, 'lostpointercapture', 4, 0);
    move(6, 400, 50);
    assert.deepEqual(await held(), { ...both, buttons: ['act'] });
    down(7, 500);
    canvas.dispatch('keyup', { code: 'KeyE' });
    assert.deepEqual(await held(), { ...both, buttons: ['act'] });
    await game.press('act');
    finger(page, 'pointercancel', 7, 0);
    assert.deepEqual(await held(), { ...both, buttons: ['act'] });
    await game.release('act');
    assert.deepEqual(await held(), { ...idle, stick: true });
    down(8, 540);
    move(2, 390, 50);
    page.win.dispatch('blur');
    move(2, 330, 80);
    assert.deepEqual(await held(), idle);
    canvas.dispatch('focusin');
    page.clear();
    down(2, 320);
    down(8, 540);
    move(2, 390, 60);
    const delayed = page.sent.filter(m => ['Action', 'VirtualMotion'].includes(m.event?.name));
    assert.equal(delayed.length, 2);
    await game.load(save);
    for (const message of delayed) page.worker.postMessage({ ...message, id: 0 });
    move(2, 330, 80);
    move(8, 540, 150);
    assert.deepEqual(await held(), idle, 'delayed touches belong to the old world');
    down(8, 540);
    assert.deepEqual(await held(), { ...idle, buttons: ['act'] });
    await game.suspend(true);
    down(9, 510);
    await game.suspend(false);
    assert.deepEqual(await held(), idle);
    down(2, 280);
    move(2, 380, 120);
    assert.deepEqual(await held(), { ...idle, look: [0.25, 0] });
  } finally { await game.close(); }
}
