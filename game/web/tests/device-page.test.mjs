// A page played by its game's own bindings (`devices: true`): its host, compiled with the device seams over doubles of the
// page and the worker, and what each sequence of page events sends the worker. A pointer's buttons are read from `buttons` on
// each of its events (a touch's move reporting none aside) and released when its contact ends; one pointer's contact is admitted at a time; the page's own controls
// hold actions through the device rules beside its keys; the element keys are read from is never posted; and a key up on a
// control outside the canvas keeps its default while still ending what an admitted key down began. Each case has a seeded
// mutation of the seam that it refuses. `bun test game/web/tests/device-page.test.mjs`.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { describe, test } from 'bun:test';
import { bundleJs, games, gateSeams, protocolOf, readPage, stripRingFixture } from '../build.mjs';
import { turns } from './lifecycle-cases.mjs';

import { devicePage, element, pointer, sources } from './device-harness.mjs';

const contact = (phase, at = [100, 50]) => ({ name: 'Pointer', 0: [...at, 10, 20, phase] });
const button = (number, down) => ({ name: 'Button', 0: number, 1: down });

/** Each case: a sequence of page events and what the worker must be sent for it, and a seed of the seam that it refuses. */
const cases = {
  // A cancel ends the contact and lets go of the button it held; so does a lost capture.
  async cancel(mutate) {
    const page = await devicePage({ mutate });
    page.canvas.dispatch('pointerdown', pointer(1, 1));
    page.canvas.dispatch('pointercancel', pointer(1, 0));
    page.canvas.dispatch('pointerdown', pointer(1, 1));
    page.canvas.dispatch('lostpointercapture', pointer(1, 0));
    assert.deepEqual(page.events(), [contact(0), button(0, true), contact(3), button(0, false), contact(0), button(0, true), contact(3), button(0, false)]);
  },
  // A second button pressed and released while the first is held arrives as moves whose `buttons` change.
  async chord(mutate) {
    for (const pointerLock of [false, true]) {
      const page = await devicePage({ mutate, pointerLock });
      if (pointerLock) { page.canvas.dispatch('click'); page.clear(); }
      page.canvas.dispatch('pointerdown', pointer(1, 1));
      page.canvas.dispatch('pointermove', pointer(1, 3, undefined, 2));
      page.canvas.dispatch('pointermove', pointer(1, 2));
      page.canvas.dispatch('pointerup', pointer(1, 0, undefined, 2));
      const expected = [contact(0), button(0, true), contact(1), button(2, true), contact(1), button(0, false), contact(2), button(2, false)];
      assert.deepEqual(page.events(), expected.filter(e => !pointerLock || e.name !== 'Pointer'));
    }
  },
  // A touch in contact holds its button until it lifts, though a move of it reports `buttons` 0 (as one browser's does); a
  // mouse's move that reports 0 lets go.
  async touch(mutate) {
    const page = await devicePage({ mutate });
    const touch = (id, buttons, at) => ({ ...pointer(id, buttons, at), pointerType: 'touch' });
    page.canvas.dispatch('pointerdown', touch(1, 1));
    page.canvas.dispatch('pointermove', touch(1, 0, [120, 60]));
    page.canvas.dispatch('pointerup', touch(1, 0, [120, 60]));
    page.canvas.dispatch('pointerdown', { ...pointer(2, 1), pointerType: 'mouse' });
    page.canvas.dispatch('pointermove', { ...pointer(2, 0, [120, 60]), pointerType: 'mouse' });
    assert.deepEqual(page.events(), [contact(0), {...button(0, true), touch:true}, contact(1, [120, 60]), contact(2, [120, 60]), {...button(0, false), touch:true},
      contact(0), button(0, true), contact(1, [120, 60]), button(0, false)]);
  },
  // While a touch holds the contact, a mouse that moves, presses and lets go over the canvas is not sent.
  async another(mutate) {
    const page = await devicePage({ mutate });
    page.canvas.dispatch('pointerdown', pointer(1, 1));
    page.canvas.dispatch('pointermove', pointer(2, 0, [300, 300]));
    page.canvas.dispatch('pointerdown', pointer(2, 1, [300, 300]));
    page.canvas.dispatch('pointerup', pointer(2, 0, [300, 300]));
    page.canvas.dispatch('pointermove', pointer(1, 1, [120, 60]));
    page.canvas.dispatch('pointerup', pointer(1, 0, [120, 60]));
    page.canvas.dispatch('pointermove', pointer(2, 0, [300, 300]));
    assert.deepEqual(page.events(), [contact(0), button(0, true), contact(1, [120, 60]), contact(2, [120, 60]), button(0, false), contact(1, [300, 300])]);
  },
  // A touch's tap on a captured page's canvas is sent as a contact and asks for no capture, nor does a click after it that names
  // no pointer; a mouse's click asks for capture and sends no absolute contact while playing, so it cannot tap-act before lock.
  async touchTap(mutate) {
    const page = await devicePage({ mutate, pointerLock: true });
    const touch = (id, buttons) => ({ ...pointer(id, buttons), pointerType: 'touch' });
    page.canvas.dispatch('pointerdown', touch(1, 1));
    page.canvas.dispatch('pointerup', touch(1, 0));
    page.canvas.dispatch('click', { pointerType: 'touch' });
    page.canvas.dispatch('click', { pointerType: '' });
    assert.deepEqual([page.grants(), page.pauses()], [0, 0]);
    assert.deepEqual(page.events(), [contact(0), { ...button(0, true), touch: true }, contact(2), { ...button(0, false), touch: true }]);
    page.clear();
    page.canvas.dispatch('pointerdown', { ...pointer(2, 1), pointerType: 'mouse' });
    page.canvas.dispatch('pointerup', { ...pointer(2, 0), pointerType: 'mouse' });
    page.canvas.dispatch('click', { pointerType: 'mouse' });
    assert.deepEqual([page.grants(), page.pauses()], [1, 0]);
    assert.deepEqual(page.events().filter(e => e.name === 'Pointer'), []);
    assert.deepEqual(page.events().filter(e => e.name === 'Button'), [button(0, true), button(0, false)]);
  },
  // An unlocked mouse capture click on a playing pointer-lock page never emits an absolute contact (so it cannot tap-act
  // beside an unlit beacon).
  async mouseCapture(mutate) {
    const page = await devicePage({ mutate, pointerLock: true });
    page.canvas.dispatch('pointerdown', { ...pointer(2, 1), pointerType: 'mouse' });
    page.canvas.dispatch('pointerup', { ...pointer(2, 0), pointerType: 'mouse' });
    page.canvas.dispatch('click', { pointerType: 'mouse' });
    assert.deepEqual(page.events().filter(e => e.name === 'Pointer'), []);
    assert.equal(page.grants(), 1);
  },
  // An empty pointerType uses the same classification for both contact emission and capture: it emits an absolute contact
  // and does not request pointer lock on its click.
  async emptyPointerType(mutate) {
    const page = await devicePage({ mutate, pointerLock: true });
    page.canvas.dispatch('pointerdown', { ...pointer(1, 1), pointerType: '' });
    page.canvas.dispatch('pointerup', { ...pointer(1, 0), pointerType: '' });
    page.canvas.dispatch('click', { pointerType: '' });
    assert.deepEqual(page.events().filter(e => e.name === 'Pointer'), [contact(0), contact(2)]);
    assert.equal(page.grants(), 0);
  },
  // On a keys page, while one pointer holds the contact another's down, moves and up are not sent and it is not captured.
  async oneContact(mutate) {
    const page = await devicePage({ mutate, devices: false });
    const captured = [];
    page.canvas.setPointerCapture = id => captured.push(id);
    const finger = (id, at) => ({ ...pointer(id, 1, at), pointerType: 'touch' });
    page.canvas.dispatch('pointerdown', finger(1, [100, 50]));
    page.canvas.dispatch('pointerdown', finger(2, [300, 50]));
    page.canvas.dispatch('pointermove', finger(2, [310, 50]));
    page.canvas.dispatch('pointermove', finger(1, [140, 50]));
    page.canvas.dispatch('pointerup', finger(2, [310, 50]));
    page.canvas.dispatch('pointercancel', finger(2, [310, 50]));
    page.canvas.dispatch('lostpointercapture', finger(2, [310, 50]));
    page.canvas.dispatch('pointerup', finger(1, [140, 50]));
    page.canvas.dispatch('pointerdown', finger(2, [300, 50]));
    await turns();
    const sent = page.sent.filter(m => m.type === 'input').map(m => [m.kind[0].phase.name, m.kind[0].position.map(v => v / 64)]);
    assert.deepEqual(sent, [['Down', [90, 30]], ['Move', [130, 30]], ['Up', [130, 30]], ['Down', [290, 30]]]);
    assert.deepEqual(captured, [1, 2]);
  },
  // The page's own control holds its action through the device rules; a loss of focus lets go of it, so a press after it is sent.
  async controls(mutate) {
    const page = await devicePage({ bridge: true, mutate });
    await page.game.press('act');
    page.win.dispatch('blur');
    await page.game.press('act');
    await page.game.release('act');
    await turns();
    assert.deepEqual(page.sent.filter(m => ['input', 'device'].includes(m.type)).map(m => m.type === 'input' ? m.kind : m.event),
      [{ name: 'Action', 0: 'act', 1: true }, { name: 'Focus', 0: false }, { name: 'Action', 0: 'act', 1: true }, { name: 'Action', 0: 'act', 1: false }]);
  },
  // A page with no bridge reads keys from the element it names, and starts.
  async keyTarget(mutate) {
    const page = await devicePage({ mutate, keyTarget: () => element('section') });
    assert.equal(page.sent.find(m => m.type === 'start').options.keyTarget, undefined);
  },
  async typing(mutate) {
    const page = await devicePage({ devices: false, keys: { KeyD: 'act' }, bridge: true, mutate });
    page.clear();
    page.canvas.dispatch('keydown', { code: 'KeyD', target: element('input') });
    assert.equal(page.sent.length, 0, 'editing is not a game press');
  },
  async editor(mutate) {
    for (const devices of [false, true]) {
      const keys = { KeyD: 'act', ArrowRight: 'act' };
      const world = element('main');
      const page = await devicePage({ devices, keys, mutate, bridge: true, keyTarget: () => world });
      const inputs = () => devices ? page.events().filter(e => e.name === 'Key') : page.sent.filter(m => m.type === 'input').map(m => m.kind);
      const edges = devices
        ? [true, false].flatMap(down => Object.keys(keys).map(code => ({ name: 'Key', 0: code, 1: down })))
        : [{ name: 'Pressed', 0: 'act' }, { name: 'Released', 0: 'act' }];
      for (const target of [element('input', world), element('select', world), element('textarea', world), { isContentEditable: true }]) {
        page.clear();
        for (const code of Object.keys(keys)) world.dispatch('keydown', { code });
        world.dispatch('focusin', { target });
        assert.deepEqual(inputs(), edges, 'the field releases held keys once on entry');
        for (const code of Object.keys(keys)) {
          assert(!world.dispatch('keyup', { code, target }).defaultPrevented);
          assert(!world.dispatch('keydown', { code, target }).defaultPrevented);
          world.dispatch('keydown', { code, repeat: true });
        }
        assert.deepEqual(inputs(), edges, 'typing and repeats do not press game keys');
      }
      if (!devices) {
        page.clear();
        await page.game.press('act');
        world.dispatch('keydown', { code: 'KeyD' });
        world.dispatch('focusin', { target: element('input', world) });
        assert.deepEqual(inputs(), edges.slice(0, 1), 'the page button still holds the action');
        await page.game.release('act');
        assert.deepEqual(inputs(), edges);
      }
    }
  },
  // Space on a focused button keeps its default (it activates on the up) and is not sent; a key down on the canvas is still
  // owed its up after focus moves to the button.
  async control(mutate) {
    const page = await devicePage({ bridge: true, mutate, keyTarget: canvas => { const world = element('div'); canvas.parent = world; return world; } });
    const pause = element('button', page.canvas.parent), world = page.canvas.parent;
    const down = world.dispatch('keydown', { code: 'KeyW', target: page.canvas });
    const space = [world.dispatch('keydown', { code: 'Space', target: pause }), world.dispatch('keyup', { code: 'Space', target: pause })];
    const up = world.dispatch('keyup', { code: 'KeyW', target: pause });
    assert.deepEqual([down, ...space, up].map(e => e.defaultPrevented), [true, false, false, true]);
    assert.deepEqual(page.events(), [{ name: 'Key', 0: 'KeyW', 1: true }, { name: 'Key', 0: 'KeyW', 1: false }]);
  },
};

/** Each case's seed: a mutation of the built host undoing what the case holds, as `[from, to]` text. */
const seeds = {
  cancel: ['const now = phase > 1 ? 0 :', 'const now = phase === 2 ? 0 : phase === 3 ? pressed :'],
  chord: [': touch && phase && !(event.buttons & 31) ? pressed : event.buttons & 31;', ': phase ? pressed : event.buttons & 31;'],
  touch: ['const now = phase > 1 ? 0 : touch && phase && !(event.buttons & 31) ? pressed : event.buttons & 31;', 'const now = phase > 1 ? 0 : event.buttons & 31;'],
  another: ["else if (owner !== event.pointerId) {", 'else if (owner !== event.pointerId && !phase) {'],
  controls: ["BRIDGE && buttons.clear(); device({ name: 'Focus', 0: false }, e)", "device({ name: 'Focus', 0: false })"],
  touchTap: ["if ((e.pointerType || pressedBy) === 'mouse') grab();", 'grab();'],
  mouseCapture: ["if (!phase) absolute = !owns() && (!playing() || event.pointerType !== 'mouse');", 'if (!phase) absolute = !owns();'],
  emptyPointerType: ["listen(canvas, 'pointerdown', e => { pressedBy = e.pointerType || ''; });", "listen(canvas, 'pointerdown', e => { pressedBy = e.pointerType || 'mouse'; });"],
  oneContact: ['    if (contacts.size && !contacts.has(e.pointerId)) return;\n', ''],
  keyTarget: ['const { onError: _, keyTarget: __, ...workerOptions } = options;', 'const { onError: _, ...workerOptions } = options;'],
  typing: ['if (BRIDGE && outside(event))', 'if (false)'],
  editor: ["'focusin'", "'ignored'"],
  control: ["    if (ours(event)) event.preventDefault();\n    if (!down) return releaseKey(", "    if (!event.ctrlKey) event.preventDefault();\n    if (!down) return releaseKey("],
};

describe('a device page sends the worker what its page events mean', () => {
  for (const [name, run] of Object.entries(cases)) {
    test(name, () => run(source => source));
    test(`seeded: ${name} refuses its seed`, async () => {
      const [from, to] = seeds[name];
      const mutate = source => { assert.equal(source.split(from).length, 2, `the seed's text is in the host once: ${from}`); return source.replace(from, () => to); };
      await assert.rejects(run(mutate), error => !error.message.includes("the seed's text is in the host once"));
    });
  }
});

const travelCases = (await readFile('game/session/tests/fixtures/pointer-travel.txt','utf8')).trim().split('\n')
  .filter(s => !s.startsWith('#')).map(s => s.split('|').map(p => p.trim().split(/\s+/).map(Number)));

async function travel(mutate) {
  const p = await devicePage({pointerLock:true, mutate});
  const move = ([movementX,movementY]) => p.canvas.dispatch('mousemove', {movementX,movementY});
  move([90,4]);
  assert.deepEqual(p.events(), []);
  p.canvas.dispatch('click');
  assert.equal(p.grants(),1);
  assert.deepEqual(p.events(), [{name:'PointerLock',0:true}]);
  for (const [, ...parts] of travelCases) {
    p.clear();
    parts.forEach(move);
    assert.deepEqual(p.events(), parts.map(delta => ({name:'Motion', 0:delta})));
  }
  for (const [deltaMode, deltaX, deltaY, expected] of [[0,8,-32,[1/16,1/16]],[1,-2,3,[1,1]],[2,1,-1,[50,37.5]]]) {
    p.clear();
    assert(p.canvas.dispatch('wheel',{deltaMode,deltaX,deltaY}).defaultPrevented);
    assert.deepEqual(p.events(), [{name:'Wheel',0:[deltaX,deltaY,...expected]}]);
  }
  const wheelTable = await readFile('game/session/tests/fixtures/wheel-travel.txt','utf8');
  for (const row of wheelTable.trim().split('\n').filter(s => !s.startsWith('#'))) {
    const pixels = row.split('|').slice(1).flatMap(group => group.trim().split(/\s+/).map(Number));
    p.clear();
    for (const deltaY of pixels) p.canvas.dispatch('wheel', {deltaMode:0, deltaX:0, deltaY});
    assert.deepEqual(p.events(), pixels.map(px => ({name:'Wheel', 0:[0,px,1/16,1/16]})));
  }
  p.doc.exitPointerLock();
  p.clear();
  move([90,4]);
  assert.deepEqual(p.events(), []);
  assert.equal(p.pauses(),1);
  assert(!p.canvas.dispatch('wheel',{deltaMode:1,deltaY:1}).defaultPrevented);
}

test('a canvas-local wheel shares an absolute drag without requesting pointer lock', async () => {
  const p = await devicePage({wheel:true, held:false});
  try {
    const wheel = (mode, x, y) => p.canvas.dispatch('wheel',{deltaMode:mode,deltaX:x,deltaY:y});
    p.canvas.dispatch('focusout',{relatedTarget:null});
    assert(wheel(0,0,0.25).defaultPrevented);
    assert.deepEqual(p.events().filter(e=>e.name==='Focus'),[{name:'Focus',0:false}]);
    p.canvas.dispatch('pointerdown',pointer(7,1,[110,70]));
    p.canvas.dispatch('pointermove',pointer(7,1,[116,75]));
    assert(wheel(1,0,1).defaultPrevented);
    assert(wheel(2,1,1).defaultPrevented);
    p.canvas.dispatch('pointerup',pointer(7,0,[116,75]));
    p.canvas.dispatch('click',{pointerType:'mouse'});
    assert.equal(p.grants(),0);
    assert.deepEqual(p.events().filter(e=>e.name==='Pointer'),[contact(0,[110,70]),contact(1,[116,75]),contact(2,[116,75])]);
    assert.deepEqual(p.events().filter(e=>e.name==='Wheel').map(e=>e[0]),[[0,.25,1/16,1/16],[0,1,1,1],[1,1,800/16,600/16]]);
    assert.equal(p.win.dispatch('wheel',{deltaMode:1,deltaY:1}).defaultPrevented,false);
    await p.game.suspend(true);
    assert.equal(wheel(1,0,1).defaultPrevented,false);
    await p.game.suspend(false);
    await p.game.rebind('jump Space');
    assert.equal(wheel(1,0,1).defaultPrevented,false);
  } finally { await p.game.close(); }
});

test('the captured page forwards the callback table and converts wheel modes', () => travel(s => s));
for (const [name, from, to] of [
  ['unowned motion', 'if (captured && owns()) device', 'if (true) device'],
  ['rounding at the callback', '[e.movementX,e.movementY]', '[Math.round(e.movementX),Math.round(e.movementY)]'],
  ['pixel wheel as lines', 'size : 1) / 16', 'size : 1)'],
  ['loss without pause', 'if (notify && active && !hold) options.onPointerLockLost', 'if (false) options.onPointerLockLost'],
]) test('seeded: ' + name, () => assert.rejects(travel(s => {assert(s.includes(from));return s.replace(from,to);}), {name:'AssertionError'}));

test('suspension, close, withdrawal, blur and request refusal release capture', async () => {
  for (const end of ['suspend','close','withdraw','blur','error']) {
    const p = await devicePage({pointerLock:true});
    if (end === 'error') p.canvas.requestPointerLock = () => p.doc.dispatch('pointerlockerror');
    p.canvas.dispatch('click');
    if (end === 'suspend') await p.game.suspend(true);
    if (end === 'close') await p.game.close();
    if (end === 'withdraw') await p.game.rebind('act KeyF');
    if (end === 'blur') p.win.dispatch('blur');
    assert(!p.doc.pointerLockElement,end);
    assert(p.events().some(e => e.name === 'PointerLock' && !e[0]),end);
  }
});

// The fixed test schema keeps this check independent of a Rust build. The page
// description and message table still select the scripts and protocol to bundle.
async function unlockedModules(game) {
  const read = path => readFile(path, 'utf8');
  const messages = protocolOf(JSON.parse(await read('game/web/messages.json')), game.devices ? ['devices'] : []);
  const wire = await read('game/web/wire.mjs');
  const modules = {
    './host.mjs': sources.host,
    './worker.mjs': sources.worker,
    './schema.mjs': 'export const input = {}, argumentsShape = {}, tickRate = 60, seed = 1n;',
    './protocol.mjs': `export const messages = ${JSON.stringify(messages)};`,
    './wire.mjs': 'const BRIDGE = false;\n' + wire.replace('function encode(value, shape, bytes)', 'function encode(value, shape)'),
    './record.mjs': await read('game/web/record.mjs'),
    './refusal.mjs': await read('game/web/refusal.mjs'),
    './ring/ring.mjs': stripRingFixture(await read('gpu/ring/ring.mjs')).replaceAll('EXACT_GPU_TIMESTAMPS', 'false'),
    './ring/command-reader.mjs': (await read('gpu/ring/command-reader.mjs'))
      .replaceAll('EXACT_GPU_MIPS', 'false').replaceAll('EXACT_GPU_COMPUTE', 'false'),
    './ring/reply-schema.mjs': await read('gpu/ring/reply-schema.mjs'),
    './ring/shared/replies.mjs': await read('gpu/web/shared/replies.mjs'),
  };
  gateSeams(modules, game, false, false);
  return modules;
}

const lockCode = /pointerLock|grabPointer|pointerWanted|wantsPointer|devices_(lock|motion|wheel|wants)/i;
for (const [page, game, expected] of [
  ['Drift', await readPage('game/web/fixture'), {
    host: '52288cf9e08fd1c06e3d8f30ad31162185ca7e03fbfffae7e251854182fe9a88',
    worker: 'c939ee6c5a968c8b45496b6be2f5def3aaeb50716a8f00958586442946e48880',
  }],
  ['device page', { devices: true, startText: '{}' }, {
    host: 'dd62fc8f1a31e11ea25a9baf7f392677c0372e65716b4fbdab37436ff1385a74',
    worker: 'a4531fdc0bb9a39b79b6958ccc7e5d7a3ca3f0125e9464775e992b388f89e384',
  }],
]) {
  for (const [side, anchor, leak] of [
    ['host', 'canvas.focus();', 'canvas.requestPointerLock();'],
    ['worker', "case 'input':", "invoke('devices_lock', 1);"],
  ]) test(`pages without a lock keep the ${page} ${side} bundle byte for byte and reject a seeded leak`, async () => {
    const modules = await unlockedModules(game);
    const entry = `./${side}.mjs`;
    const bundle = async source => {
      const { chunks } = await bundleJs(entry, { ...modules, [entry]: source });
      assert.deepEqual(chunks.map(c => c.file), [`${side}.mjs`]);
      return chunks[0].code;
    };
    const noLock = code => assert.doesNotMatch(code, lockCode, `${side} ships pointer lock`);
    const code = await bundle(modules[entry]);
    noLock(code);
    assert.equal(createHash('sha256').update(code).digest('hex'), expected[side], `${side} bundle changed`);

    const seeded = await bundle(modules[entry].replace(anchor, `${anchor} ${leak}`));
    assert.throws(() => noLock(seeded), { operator: 'doesNotMatch' }, `${side} accepted ${leak}`);
  });
}

async function closingDuringRequest(mutate) {
  const page = await devicePage({ pointerLock: true, mutate });
  page.canvas.requestPointerLock = () => {};
  page.canvas.dispatch('click');
  await page.game.close();
  page.doc.pointerLockElement = page.canvas;
  page.doc.dispatch('pointerlockchange');
  assert.equal(page.doc.pointerLockElement, null);
}

test('a grant delivered after close releases its canvas', () => closingDuringRequest(s => s));

test('seeded: forgetting a pending grant at close leaves its canvas captured', () =>
  assert.rejects(closingDuringRequest(s => s.replace('if (!requesting && abort.signal.aborted)', 'if (abort.signal.aborted)')), { name: 'AssertionError' }));

test('cancel and loss release every button held under lock', async () => {
  for (const end of ['pointercancel', 'lostpointercapture', 'unlock']) {
    const page = await devicePage({pointerLock:true});
    page.canvas.dispatch('click');
    page.clear();
    page.canvas.dispatch('pointerdown', pointer(1, 1));
    page.canvas.dispatch('pointermove', pointer(1, 3));
    if (end === 'unlock') page.doc.exitPointerLock();
    else page.canvas.dispatch(end, pointer(1, 0));
    assert.deepEqual(page.events().filter(e => e.name === 'Button'),
      [button(0,true),button(2,true),button(0,false),button(2,false)], end);
  }
});

test('both fatal worker paths release the canvas and end device forwarding', async () => {
  for (const end of ['error', 'failure']) {
    const page = await devicePage({pointerLock:true});
    page.canvas.dispatch('click');
    const before = page.sent.length;
    if (end === 'error') page.worker.onerror({message:'worker stopped', preventDefault() {}});
    else page.worker.onmessage({data:{type:'failure',error:'worker stopped'}});
    assert.equal(page.doc.pointerLockElement, null);
    page.canvas.dispatch('mousemove', {movementX:5,movementY:1});
    page.canvas.dispatch('keydown', {code:'KeyL'});
    page.canvas.dispatch('click');
    assert.equal(page.sent.length, before);
  }
});

test('a refused request tells the pause control why capture failed', async () => {
  for (const asynchronous of [false, true]) {
    const page = await devicePage({pointerLock:true});
    const error = new Error('sandbox requires allow-pointer-lock');
    page.canvas.requestPointerLock = () => { if (asynchronous) return Promise.resolve().then(() => { page.doc.dispatch('pointerlockerror'); throw error; }); throw error; };
    page.canvas.dispatch('click');
    await turns();
    assert.match(String(page.reason()), /sandbox requires allow-pointer-lock/);
    assert.equal(page.pauses(),1);
  }
});

test('a motion-only page leaves scrolling to the page during capture', async () => {
  const p = await devicePage({pointerLock:true, wheel:false});
  p.canvas.dispatch('click');
  p.clear();
  assert.equal(p.canvas.dispatch('wheel',{deltaMode:0,deltaY:16}).defaultPrevented, false);
  assert.deepEqual(p.events(), []);
});

test('the session withdrawing capture releases the canvas', async () => {
  const p = await devicePage({pointerLock:true});
  p.canvas.dispatch('click');
  p.worker.onmessage({data:{type:'pointerWanted',value:false}});
  assert.equal(p.doc.pointerLockElement,null);
  p.canvas.dispatch('click');
  assert.equal(p.grants(),1);
  p.worker.onmessage({data:{type:'pointerWanted',value:true}});
  p.canvas.dispatch('click');
  assert.equal(p.grants(),2);
});

test('a press carried into capture keeps its button until up', async () => {
  const p = await devicePage({pointerLock:true});
  p.canvas.dispatch('pointerdown', pointer(1,1));
  p.game.grabPointer();
  assert.deepEqual(p.events().filter(e => e.name === 'Button'), [button(0,true)]);
  p.canvas.dispatch('pointerup', pointer(1,0));
  assert.deepEqual(p.events().filter(e => e.name === 'Button'), [button(0,true),button(0,false)]);
  assert.deepEqual(p.events().filter(e => e.name === 'Pointer'), [contact(0),contact(3)]);
});

test('a press after the browser locks owes no absolute cancel', async () => {
  const p = await devicePage({pointerLock:true});
  p.canvas.requestPointerLock = () => {};
  p.game.grabPointer();
  p.doc.pointerLockElement = p.canvas;
  p.canvas.dispatch('pointerdown', pointer(1,1));
  p.doc.dispatch('pointerlockchange');
  p.canvas.dispatch('pointerup', pointer(1,0));
  assert.deepEqual(p.events().filter(e => e.name === 'Pointer'), []);
});


test('a CSS wheel line is sixteen pixels at every display scale', async () => {
  for (const ratio of [1,1.25,1.5,1.75,2,3]) {
    const p = await devicePage({pointerLock:true, ratio});
    p.game.grabPointer();
    for (const count of [1,3,7,10]) {
      p.clear();
      for (let i = 0; i < count; i++) {
        const deltaY = Math.floor((i+1)*16/count) - Math.floor(i*16/count);
        p.canvas.dispatch('wheel', {deltaMode:0,deltaX:0,deltaY});
      }
      const wheel = p.events().filter(e => e.name === 'Wheel');
      assert.equal(wheel.length,count);
      assert.equal(wheel.reduce((sum,e) => sum + e[0][1]*e[0][3], 0),1);
    }
    await p.game.close();
  }
});

test('a split page and pixels meet exactly one wheel line', async () => {
  for (const pages of [[0.015625],[0.004,0.011625]]) {
    const p = await devicePage({pointerLock:true, ratio:1.5});
    p.game.grabPointer();
    p.clear();
    for (const y of pages) p.canvas.dispatch('wheel',{deltaMode:2,deltaX:0,deltaY:y});
    p.canvas.dispatch('wheel',{deltaMode:0,deltaX:0,deltaY:6.625});
    // At this magnitude every callback is an integer number of these fractions of a line.
    let total = 0n;
    for (const e of p.events()) {
      const [, y, ,factor=1] = e[0];
      total += BigInt(y * 2**60) * BigInt(factor * 16) / 16n;
    }
    assert.equal(total,2n**60n);
  }
});

test('the pointer guide and wheel comment describe platform input in its own units', async () => {
  const guide = await readFile('game/GUIDE.md', 'utf8');
  const source = await readFile('game/native/src/window/pointer.rs', 'utf8');
  const comment = source.match(/(?:^\/\/\/[^\n]*\n)+(?=pub\(super\) fn wheel\()/m)[0];
  const units = (guide, comment) => {
    assert.doesNotMatch(guide + comment, /\bwinit\b/i);
    for (const term of ['AppKit', 'points', 'Raw Input', 'counts', 'Wayland', 'surface coordinates', 'XInput2', 'valuator']) {
      assert(guide.includes(term), term);
    }
  };
  units(guide, comment);
  assert.throws(() => units(guide, 'Winit supplies wheel travel.'), {name:'AssertionError'});
});

test('greybox keyboard-only Resume before any pointerdown asks for no pointer lock', async () => {
  const html = await readFile('game/fixtures/greybox/web/index.html', 'utf8');
  const script = html.match(/<script type="module">([\s\S]*?)<\/script>/)[1];
  const run = async (src, steps) => {
    const els = Object.fromEntries(['#title', '#world', '#beacons', '#pause', '#won', '#error', '#play', '#again', 'canvas'].map(k => [k, { hidden: false, textContent: '', focus() {} }]));
    const docListeners = {};
    let grabs = 0, suspended = [];
    const fakeGame = { save: async () => new Uint8Array(), suspend: async v => { suspended.push(v); }, grabPointer() { grabs++; }, load: async () => {} };
    const body = src.replace(/import \{ open \} from '\.\/host\.mjs';/, '');
    const fn = new Function('open', 'document', 'window', 'location', 'URLSearchParams', body);
    const doc = { querySelector: s => els[s], addEventListener(t, f) { (docListeners[t] ??= []).push(f); } };
    fn(async () => fakeGame, doc, {}, { search: '' }, URLSearchParams);
    await els['#play'].onclick();
    await steps({ els, docListeners, grabs: () => grabs, suspended });
    return grabs;
  };
  // Keyboard-only pause and Resume before any pointerdown never calls grabPointer.
  const kbGrabs = await run(script, async ({ els }) => {
    await els['#pause'].onclick({ pointerType: '' });
    await els['#pause'].onclick({ pointerType: '' });
  });
  assert.equal(kbGrabs, 0);
  // Seeded mutation initializing pressedBy = 'mouse' is refused.
  const seeded = script.replace("let pressedBy = '';", "let pressedBy = 'mouse';");
  assert.notEqual(seeded, script);
  assert.equal(await run(seeded, async ({ els }) => {
    await els['#pause'].onclick({ pointerType: '' });
    await els['#pause'].onclick({ pointerType: '' });
  }), 1);
  // Mouse Resume asks for capture; touch Resume after touch pointerdown does not.
  const mouseGrabs = await run(script, async ({ els, docListeners }) => {
    for (const f of docListeners.pointerdown ?? []) f({ pointerType: 'mouse' });
    await els['#pause'].onclick({ pointerType: 'mouse' });
    await els['#pause'].onclick({ pointerType: 'mouse' });
  });
  assert.equal(mouseGrabs, 1);
  const touchGrabs = await run(script, async ({ els, docListeners }) => {
    for (const f of docListeners.pointerdown ?? []) f({ pointerType: 'touch' });
    await els['#pause'].onclick({ pointerType: 'touch' });
    await els['#pause'].onclick({ pointerType: '' });
  });
  assert.equal(touchGrabs, 0);
});

test('sounding fallback HTML stays unchanged while interactive Drift carries touch CSS and copy', async () => {
  assert.equal(games.drift.html, 'index.html', 'interactive Drift must select its own HTML');
  assert.equal(games.sounding.html, undefined, 'Sounding must keep the fallback HTML');
  const shared = await readFile('game/web/index.html', 'utf8');
  const drift = await readFile('game/web/fixture/index.html', 'utf8');
  assert(!shared.includes('touch-action:none'), 'sounding fallback HTML must not disable touch gestures');
  assert(!shared.includes('drag across'), 'sounding fallback HTML must not advertise drag steering');
  assert(drift.includes('touch-action:none'), 'interactive Drift HTML must set touch-action:none');
  assert(drift.includes('drag across'), 'interactive Drift HTML must document drag steering');
});
