import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'bun:test';
import { parseAst } from 'rolldown/parseAst';

const source = await readFile('game/web/worker.mjs', 'utf8');
const serve = parseAst(source).body.find(n => n.type === 'ExportNamedDeclaration' && n.declaration?.id?.name === 'serve').declaration;
const declaration = serve.body.body.find(n => n.type === 'VariableDeclaration' && n.declarations.some(d => d.id.name === 'publish'));
const publish = source.slice(declaration.start, declaration.end);
function delivery(seed = false) {
  const body = seed ? publish.replace('if (bridgeBusy) return;', '') : publish;
  return new Function(`let bridgeHistory = 1, stopped = false, pointer = 0, wasm = { bridge_history: () => 1n };
    let bridge = 1, bridgeBusy = false, BRIDGE = true, current = 0, taken = [], packets = [];
    const invoke = () => taken.push(current), output = () => { const bytes = new Uint8Array(8), view = new DataView(bytes.buffer); view.setUint32(0, 1, true); view.setUint32(4, current, true); return bytes; };
    const record = (type, data) => ({ type, ...data }), postMessage = p => packets.push(p);
    ${body}
    return { change(n) { current = n; publish(); }, ack() { bridgeBusy = false; publish(); }, packets, taken };`)();
}
function bounded(seed) {
  const reader = delivery(seed);
  reader.change(0);
  for (let n = 1; n <= 1_000; n++) reader.change(n);
  assert.equal(reader.packets.length, 1, 'one packet awaits acknowledgement');
  assert.deepEqual(reader.taken, [0], 'a busy page leaves the world reader unread');
  reader.ack();
  assert.equal(reader.packets.length, 2);
  assert.equal(new DataView(Uint8Array.from(reader.packets[1].bytes).buffer).getUint32(4, true), 1_000);
}
test('one outstanding packet coalesces a thousand changes at the world reader', () => bounded(false));
test('posting without an acknowledgement is refused by the same check', () => assert.throws(() => bounded(true), /one packet awaits acknowledgement/));

const hostSource = await readFile('game/web/host.mjs', 'utf8');
const codecSource = (await readFile('game/web/wire.mjs', 'utf8')).replaceAll('BRIDGE', 'true').replaceAll('export ', '');
const codec = new Function(codecSource + '\nreturn { encode, decode, encodedSize };')();
function property(node, name) {
  if (node?.type === 'Property' && node.key.name === name) return node.value;
  for (const value of Object.values(node ?? {})) for (const child of [value].flat()) {
    if (child?.type) { const found = property(child, name); if (found) return found; }
  }
}
const sendNode = property(parseAst(hostSource), 'send');
const sendSource = hostSource.slice(sendNode.start, sendNode.end);
function sender(shape, seed = false) {
  const body = seed ? sendSource.replace('sends.size >= 64', 'false') : sendSource;
  return new Function('encode', 'encodedSize', 'messagesIn', `
    let sequence = 0, capacity; const closing = false, sends = new Map(), queued = [];
    const request = (type, data) => { sequence++; queued.push(data.kind); return Promise.resolve(); };
    return { send: ${body}, sends, queued };
  `)(codec.encode, codec.encodedSize, { add: shape });
}
function countBound(seed) {
  const page = sender('U8', seed);
  for (let n = 0; n < 64; n++) page.send('add', n);
  let read = 0;
  assert.throws(() => page.send('add', { get value() { read++; return 0; } }), {
    code: 'game.input-capacity', topic: 'add', message: 'add: 64 messages wait for a tick; fix: wait for a tick',
  });
  assert.equal(read, 0, 'the full queue is refused before walking a value');
  assert.equal(page.queued.length, 64);
}
test('send reserves at most 64 messages until a tick takes them', () => countBound(false));
test('a count limit removed from send is refused', () => assert.throws(() => countBound(true)));
test('send reserves at most 64 KiB and names its topic and fix', () => {
  const page = sender({ seq: 'U8', max: 65536 });
  page.send('add', Array(65532).fill(0));
  assert.throws(() => page.send('add', []), {
    code: 'game.input-capacity', topic: 'add', message: /payload budget.*wait for a tick$/,
  });
  for (const value of [Array(65533).fill(0), [-1]]) {
    assert.throws(() => page.send('add', value), error => error.code === 'game.invalid-input'
      && error.topic === 'add' && !error.message.includes('wait for a tick'));
  }
  page.sends.clear();
  page.send('add', []);
  assert.equal(page.queued.length, 2);
});

function find(node, predicate) {
  if (predicate(node)) return node;
  for (const value of Object.values(node ?? {})) for (const child of [value].flat()) {
    if (child?.type) { const found = find(child, predicate); if (found) return found; }
  }
}
const hostTree = parseAst(hostSource);
const actionNode = find(hostTree, n => n?.type === 'VariableDeclarator' && n.id.name === 'action' && n.init?.type === 'LogicalExpression');
const actionSource = hostSource.slice(actionNode.init.start, actionNode.init.end);
function unboundAction(seed) {
  const body = seed ? actionSource.replace('actions.includes(name)', 'Object.values(keys).includes(name)') : actionSource;
  const { action, inputs } = new Function(`const BRIDGE = true, closing = false, actions = ['move', 'button-only'], keys = { KeyD: 'move' }, held = new Set(), buttons = new Set(), inputs = [];
    const request = (_, value) => { inputs.push(value.kind); return Promise.resolve(); };
    return { action: ${body}, inputs };`)();
  action('button-only', true); action('button-only', false);
  assert.deepEqual(inputs, [{ name: 'Pressed', 0: 'button-only' }, { name: 'Released', 0: 'button-only' }]);
  assert.throws(() => action('unknown', true), /declare the action/);
}
test('a declared page action needs no key binding', () => unboundAction(false));
test('requiring a key binding refuses the unbound-action check', () => assert.throws(() => unboundAction(true), /unknown action button-only/));
const workerTree = parseAst(source);
const reconcileNode = find(workerTree, n => n?.type === 'VariableDeclarator' && n.id.name === 'reconcile');
const reconcileSource = source.slice(reconcileNode.init.start, reconcileNode.init.end);
test('keys and buttons reconcile with the loaded world through one function', () => {
  for (const [physical, buttons, world, expected] of [
    [[], [], ['move'], ['Released']], [['KeyD'], [], [], ['Pressed']],
    [[], ['move'], [], ['Pressed']], [['KeyD'], ['move'], ['move'], []],
  ]) {
    const inputs = [], desired = new Set(physical.map(() => 'move').concat(buttons));
    const reconcile = new Function('levels', 'world', 'inputs', `
      const BRIDGE = true, GAMEPAD = false, input = {}, pointer = 1, wasm = { next_tick: () => 0n };
      const invoke = () => {}, output = () => [], decode = () => world, put = () => {}, encode = value => { inputs.push(value); return []; };
      let inputCount = 0, inputBytes = 0, inputThrough = { id: 0, at: 0n };
      return ${reconcileSource};
    `)(desired, world.map(name => ({ player: 0, kind: { name: 'Pressed', 0: name } })), inputs);
    reconcile();
    assert.deepEqual(inputs.map(input => input.kind.name), expected);
  }
});
const invokeNode = find(workerTree, n => n?.type === 'VariableDeclarator' && n.id.name === 'invoke');
const invokeSource = source.slice(invokeNode.init.start, invokeNode.init.end);
function resets(seed) {
  let reconciled = 0;
  const body = seed ? invokeSource.replace('reconcile();', 'void 0;') : invokeSource;
  const invoke = new Function('reconcile', `const current = () => {}; const BRIDGE = true, failed = false, pointer = 1, wasm = { panicked: () => false, load: () => 0, restore: () => 0, rewind: () => 0 }; return ${body};`)(() => reconciled++);
  for (const name of ['load', 'restore', 'rewind']) invoke(name);
  assert.equal(reconciled, 3, 'each completed reset reconciles page levels');
}
test('load, restore and rewind reconcile before returning', () => resets(false));
test('a reset that skips reconciliation is refused', () => assert.throws(() => resets(true), /each completed reset/));
const inputCase = find(serve, n => n?.type === 'SwitchCase' && n.test?.value === 'input');
const admission = source.slice(inputCase.consequent[0].start, inputCase.consequent.at(-1).end);
test('raw input is checked against the topic before wasm admits it', () => {
  for (const seed of [false, true]) {
    let admitted = 0;
    const body = seed ? admission.slice(admission.indexOf('put(encode')) : admission;
    const input = new Function('decode', 'invoke', `const BRIDGE = true, messagesIn = { add: { record: [['amount', 'I32']] } }, wasm = { next_tick: () => 0n }, pointer = 0, input = {};
      let inputCount = 0, inputBytes = 0, inputThrough = { id: 0, at: 0n };
      const put = () => {}, encode = () => [], schedule = () => {};
      return data => { ${body} };`)(codec.decode, () => admitted++);
    const check = () => assert.throws(() => input({ kind: { name: 'Message', 0: { topic: 'add', payload: [] } } }), /add:.*fix:/);
    if (seed) assert.throws(check); else { check(); assert.equal(admitted, 0); }
  }
});
