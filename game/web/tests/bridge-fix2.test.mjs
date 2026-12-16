import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'bun:test';
import { parseAst } from 'rolldown/parseAst';

function find(node, predicate) {
  if (predicate(node)) return node;
  for (const value of Object.values(node ?? {})) for (const child of [value].flat()) {
    if (child?.type) { const found = find(child, predicate); if (found) return found; }
  }
}
const worker = await readFile('game/web/worker.mjs', 'utf8'), host = await readFile('game/web/host.mjs', 'utf8');
const wt = parseAst(worker), ht = parseAst(host);
function variable(source, tree, name) {
  const n = find(tree, n => n?.type === 'VariableDeclarator' && n.id.name === name);
  return source.slice(n.init.start, n.init.end);
}
const inputCase = find(wt, n => n?.type === 'SwitchCase' && n.test?.value === 'input');
const input = worker.slice(inputCase.consequent[0].start, inputCase.consequent.at(-1).end);
const liveNode = find(wt, n => n?.type === 'FunctionDeclaration' && n.id.name === 'live');
const liveSource = worker.slice(liveNode.start, liveNode.end);
function credits(seed, liveClock) {
  const advance = variable(worker, wt, 'advance');
  const live = liveSource;
  const ran = variable(worker, wt, 'ran').replace(seed ? ' && wasm.next_tick(pointer) > inputThrough.at' : /$^/, '');
  return new Function(`
    const away = null, attend = () => {};
    const BRIDGE = true, SOUND = false, pointer = 0, messagesIn = { add: 'U8' }, input = {}, levels = new Set();
    let inputCount = 0, inputBytes = 0, inputThrough = { id: 0, at: 0n }, tick = 0n, paused = true, held = ${!liveClock}, suspended = false, failed = false, stopped = false, recovering = false, repaint = false;
    const packets = [], queued = [], wasm = { next_tick: () => tick };
    const record = (type, data) => ({ type, ...data }), postMessage = m => packets.push(m);
    const put = () => {}, encode = value => value, decode = () => {}, schedule = () => {}, publish = () => {};
    const invoke = name => { if (name === 'input') queued.push(1); if (['advance', 'live'].includes(name) && !paused) { tick++; queued.length = 0; } };
    const turn = () => ({ draw: false, rest: false, ticks: 1 });
    const ran = ${ran};
    const advance = ${advance}; ${live}
    return { input: data => { ${input} }, advance, live, packets, queued, unpause: () => paused = false };
  `)();
}
async function creditCheck(seed, live) {
  const w = credits(seed, live), message = id => ({ id, kind: { name: 'Message', 0: { topic: 'add', payload: [1] } } });
  for (let n = 1; n <= 64; n++) w.input(message(n));
  for (let n = 0; n < 10; n++) live ? await w.live(n * 17) : w.advance(1);
  assert.equal(w.packets.length, 0, 'paused ticks return no credits');
  assert.equal(w.queued.length, 64);
  assert.throws(() => w.input(message(65)), /64 messages/);
  w.unpause(); live ? await w.live(200) : w.advance(1);
  assert.deepEqual(w.packets, [{ type: 'inputTaken', through: 64 }]);
  assert.equal(w.queued.length, 0);
  w.input(message(65));
}
for (const live of [false, true]) {
  test(`${live ? 'live' : 'held'} credits follow consumed input through ten paused advances`, () => creditCheck(false, live));
  test(`${live ? 'live' : 'held'} credits by requested ticks are refused`, () => assert.rejects(creditCheck(true, live), /paused ticks return no credits/));
}
const handlerNode = find(ht, n => n?.type === 'AssignmentExpression' && n.left?.object?.name === 'worker' && n.left?.property?.name === 'onmessage');
const handler = host.slice(handlerNode.right.start, handlerNode.right.end);
const shapeOfRows = { seq: { record: [['kind', 'U8'], ['name', 'Str'], ['payload', { seq: 'U8' }]] } };
function receiver(options, seed = false) {
  const failure = variable(host, ht, 'failure').replace(seed ? 'acknowledge?.();' : /$^/, '');
  let body = seed === 'withdrawal' ? handler.replace('row.kind === 3])', 'value === null])') : handler;
  if (seed === 'postError') body = body.replace(' && !(EMBED && options.onPacket)', '');
  const pending = new Map(), posted = [];
  const codec = new Function((awaitCodec).replaceAll('export ', '') + '\nreturn { encode, decode };')();
  const onmessage = new Function('options', 'pending', 'posted', 'decode', 'schema', `
    const BRIDGE = true, EMBED = !!options.onPacket, sends = new Map(), { publications, messagesOut, bridgeWire } = schema;
    const FRAME_RATE = false, mountClose = ${variable(host, ht, 'mountClose')};
    let failed = false;
    const request = type => { posted.push(type); return Promise.resolve(); }, record = (_, data) => data;
    const report = ${variable(host, ht, 'report')}; const failure = ${failure}; return ${body};
  `)(options, pending, posted, codec.decode, options.schema ?? { publications: { count: 'U32' }, messagesOut: {}, bridgeWire: shapeOfRows });
  return { pending, posted, reply: data => onmessage({ data }), deliver(name, value, shape = options.schema?.publications[name] ?? 'U32', kind = 0) {
    const rows = [{ kind, name, payload: kind === 3 ? [] : [...codec.encode(value, shape)] }];
    onmessage({ data: { type: 'published', bytes: [...codec.encode(rows, shapeOfRows)] } });
  } };
}
const awaitCodec = (await readFile('game/web/wire.mjs', 'utf8')).replaceAll('BRIDGE', 'true');
function acknowledgement(seed) {
  const order = [], r = receiver({ onPublish() { throw Error('publish failed'); }, onError() {
    assert.equal(r.pending.size, 0, 'pending requests are cleaned before error reporting');
    assert.equal(r.posted.at(-1), 'publishedAck', 'acknowledgement precedes error reporting');
    order.push('error'); throw Error('error callback failed');
  } }, seed);
  r.pending.set(7, { reject() { order.push('cleanup'); } });
  assert.throws(() => r.deliver('count', 7), /error callback failed/);
  assert.deepEqual(order, ['cleanup', 'error']);
  assert.throws(() => r.deliver('count', 8), /error callback failed/);
  assert.deepEqual(order, ['cleanup', 'error', 'error'], 'each ordinary callback refusal is reported');
  assert.equal(r.posted.length, 2, 'later publications are still acknowledged');
}
test('a throwing publication and error callback cannot lose acknowledgement or cleanup', () => acknowledgement(false));
test('a missing finally acknowledgement is refused', () => assert.throws(() => acknowledgement(true)));

test('the exported publication capacities cross at their defaults and refuse one over', async () => {
  const child = Bun.spawn(['cargo', 'run', '--quiet', '--manifest-path', 'game/Cargo.toml', '-p', 'exact-game-bridge', '--example', 'schema'], { stdout: 'pipe', stderr: 'inherit' });
  const source = await new Response(child.stdout).text();
  assert.equal(await child.exited, 0);
  const schema = await import('data:text/javascript;base64,' + Buffer.from(source).toString('base64'));
  assert.deepEqual(schema.actions, ['move', 'button-only']);
  const observed = [];
  const r = receiver({ schema, onMessage: (name, value) => observed.push([name, value]), onError: reason => assert.fail(reason) });
  r.deliver('added', { amount: -7 }, schema.messagesIn.add, 1);
  assert.deepEqual(observed, [['added', { amount: -7 }]]);
  const shape = { record: [['items', { seq: 'U8' }], ['text', 'Str']] };
  for (const value of [{ items: Array(256).fill(7), text: '' }, { items: [], text: 'x'.repeat(4096) }]) {
    const seen = [], r = receiver({ schema, onPublish: (name, value) => seen.push([name, value]), onError: e => { throw Error(e); } });
    r.deliver('payload', value, shape);
    assert.deepEqual(seen, [['payload', value]]);
  }
  for (const value of [{ items: Array(257).fill(7), text: '' }, { items: [], text: 'x'.repeat(4097) }]) {
    const r = receiver({ schema, onPublish() {}, onError: e => { throw Error(e); } });
    assert.throws(() => r.deliver('payload', value, shape), /capacity/);
  }
}, 60_000);

function withdrawal(seed) {
  const packets = [], shape = { option: 'U32' };
  const r = receiver({ schema: { publications: { choice: shape }, bridgeWire: shapeOfRows }, onPacket(rows, done) { packets.push(rows); done(); } }, seed);
  r.deliver('choice', null); r.deliver('choice', null, shape, 3);
  assert.deepEqual(packets, [[['choice', null, false]], [['choice', null, true]]], 'wire withdrawal survives decoding');
}
test('wire None remains distinct from withdrawal through the page host', () => withdrawal(false));
test('seeded null discriminator is refused by the host check', () => assert.throws(() => withdrawal('withdrawal'), /withdrawal survives/));

function refusedPost(seed) {
  const errors = [], refusals = [], r = receiver({ onPacket() {}, onError: error => errors.push(error) }, seed);
  r.pending.set(1, { message: true, reject: error => refusals.push(error.message) });
  r.reply({ type: 'reply', id: 1, error: 'command refused' });
  assert.deepEqual(errors, [], 'a refused embedded command is not a world failure');
  assert.deepEqual(refusals, ['command refused']);
}
test('embedded command rejection belongs to its post', () => refusedPost(false));
test('seeded embedded command rejection reported as world failure is refused', () => assert.throws(() => refusedPost('postError'), /world failure/));
