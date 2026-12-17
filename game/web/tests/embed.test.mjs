import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { publication } from '../plain.mjs';
import { bridgeImports, bridgePublication, bridgeSchema, countsTowardRuntimeBudget, embedSource, runtimeCeilings as ceiling } from '../build.mjs';

test('a bridge needs the exports from the bridge schema even with no actions', () => {
  const schema = 'export const publications = {}, messagesIn = {}, messagesOut = {}, bridgeWire = {};';
  assert.throws(() => bridgeImports(schema + ' // export const actions = [];'), /missing actions.*examples\/schema.rs.*Bridge::new/);
  assert.throws(() => bridgeImports('export const actions = [];'), /missing publications, messagesIn, messagesOut, bridgeWire/);
  const imports = bridgeImports(schema + ' export const actions = [];');
  assert.match(imports, /actions .*from '.\/schema.mjs'/);
});

test('the delivery manifest carries each topic in its declared direction with its wire bounds', () => {
  const delta = { record: [['file', { str: 128 }], ['values', { seq: 'I16', max: 8 }]] };
  const schema = bridgeSchema({ publications: { score: 'U32' }, messagesIn: { table: delta, zoom: 'F32' }, messagesOut: { edited: delta } });
  assert.deepEqual(JSON.parse(JSON.stringify(schema)), {
    publications: { score: bridgePublication('U32') },
    messagesIn: { table: delta, zoom: 'F32' },
    messagesOut: { edited: delta },
  });
  assert.deepEqual(bridgeSchema({}), { publications: {}, messagesIn: {}, messagesOut: {} });
});

test('embed commands must name a text input in the compiled game schema', () => {
  const messagesIn = { 'plant-life.say': { str: 4096 }, 'plant-life.away': 'U64', '$&': 'Str' };
  const embed = topic => embedSource('send(EMBED_COMMAND, text)', topic, messagesIn, true);
  assert.equal(embed('plant-life.say'), 'send("plant-life.say", text)');
  assert.throws(() => embed('plant-life.typo'), /plant-life.typo.*text input/);
  assert.throws(() => embed('plant-life.away'), /plant-life.away.*text input/);
  assert.equal(embed('$&'), 'send("$&", text)');
  assert.throws(() => embed(undefined), /text input/);
  assert.throws(() => embedSource('EMBED_COMMAND', 'commands', undefined, false), /text input/);
  assert.equal(embedSource('EMBED_COMMAND', undefined, undefined, false), 'null');
});

test('embed source stays within its fixed interface ceiling', async () => {
  const lines = (await readFile('game/web/embed.mjs', 'utf8')).trimEnd().split('\n').length;
  assert(lines <= 150, `${lines}/150 lines`);
});

test('the host and shipped script source stay within their ceilings', async () => {
  const count = async file => (await readFile(`game/web/${file}`, 'utf8')).trimEnd().split('\n').length;
  const host = await count('host.mjs') + await count('worker.mjs');
  let shipped = 0;
  for await (const file of new Bun.Glob('**/*.mjs').scan('game/web')) {
    if (!countsTowardRuntimeBudget(file) || ['build.mjs', 'build-ledger.mjs', 'development-scan.mjs', 'pages.mjs', 'head.mjs', 'bun-pin.mjs', 'bundler-pin.mjs'].includes(file)) continue;
    shipped += await count(file);
  }
  const accept = (host, shipped) => assert(host <= ceiling.host && shipped <= ceiling.shipped, `host ${host}/${ceiling.host}; shipped ${shipped}/${ceiling.shipped}`);
  accept(host, shipped);
  assert.throws(() => accept(ceiling.host + 1, shipped), /host/);
  assert.throws(() => accept(host, ceiling.shipped + 1), /shipped/);
});

test('the same structural walk converts values and describes their plain forms', () => {
  for (const [shape, value, expected] of [
    [{ record: [['nullable', 'U64']] }, { nullable: 7n }, { nullable: 7 }],
    [{ option: 'U32' }, null, null],
    [{ variants: [[0, 'annulled', []]] }, { name: 'annulled' }, 'annulled'],
  ]) {
    assert.notEqual(bridgePublication(shape).plain, null);
    assert.deepEqual(publication(shape).convert(value), expected);
  }
  const shape = { seq: { record: [['0', 'U32'], ['1', 'U32']] }, max: 256 };
  assert.equal(bridgePublication(shape).plain, null);
  assert.throws(() => publication(shape).convert([]), /no plain form/);
});

function nullable(seed) {
  const description = bridgePublication({ record: [['nullable', 'U32']] });
  if (seed && JSON.stringify(description.plain).includes('null')) description.plain = null;
  assert.notEqual(description.plain, null, 'eligibility follows structure');
}
test('seeded substring eligibility is refused', () => assert.throws(() => nullable(true), /structure/));
test('manifest ceilings count the canonical encoding, including lengths and tags', () => {
  assert.equal(bridgePublication({ record: [['items', { seq: 'U8', max: 256 }], ['text', { str: 4096 }]] }).maxEncodedBytes, 4360);
  assert.equal(bridgePublication({ option: 'U32' }).maxEncodedBytes, 5);
});

async function counted(seed) {
  let source = (await readFile('game/web/plain.mjs', 'utf8')).replace('export function', 'function');
  source = source.replace('const convert = value => {', 'const convert = value => { count++;');
  if (seed) source = source.replace('return read(value);', 'read(value); return read(value);');
  const compile = new Function(`${source}; let count = 0; return { publication, reset: () => count = 0, count: () => count };`)();
  for (const rows of [16, 128]) {
    const shape = { record: [['rows', { seq: { record: [['count', 'U32'], ['label', { str: 4096 }]] }, max: 256 }]] };
    const value = { rows: Array.from({ length: rows }, (_, count) => ({ count, label: 'value' })) };
    const p = compile.publication(shape); compile.reset();
    assert.deepEqual(p.convert(value), value);
    console.log(JSON.stringify({ rows, visits: compile.count(), bound: 2 + 3 * rows }));
    assert.equal(compile.count(), 2 + 3 * rows, 'each plain value is visited once');
  }
}
test('plain conversion visits each value once at sixteen and 128 rows', () => counted(false));
test('seeded repeated conversion is refused by the same count law', () => assert.rejects(counted(true), /visited once/));

async function documentedStart(seed) {
  const text = await readFile('llp/1183.011-a-game-in-an-app.rfc.md', 'utf8');
  let program = text.split('\n').find(line => line.startsWith('world.ready.then('));
  assert(program, 'the emitter states how readiness lifts inert');
  if (seed) program = program.replace('if(started)', '');
  for (const started of [false, true]) {
    const node = { inert: true }, world = { ready: Promise.resolve(started) };
    await new Function('world', 'node', 'worldFailed', `return ${program}`)(world, node, reason => { throw Error(reason); });
    assert.equal(node.inert, !started, 'a cancelled documented start keeps its host inert');
  }
}
test('the documented emitter lifts inert only for a completed start', () => documentedStart(false));
test('seeded documented emitter that enables a cancelled start is refused', () => assert.rejects(documentedStart(true), /keeps its host inert/));

async function emptyAttachDesign(seed) {
  let text = await readFile('llp/1183.011-a-game-in-an-app.rfc.md', 'utf8');
  if (seed) text = text.replace('including the empty attach (B10)', 'only when something changed');
  const row = text.split('\n').find(line => line.startsWith('| The record |'));
  const decision = text.split('\n').find(line => line.startsWith('**B5.'));
  assert.match(row, /empty attach.*B10/, 'record row includes the empty attach');
  assert.match(decision, /empty attach.*B10/, 'B5 includes the empty attach');
  assert.doesNotMatch(decision, /only when something changed/);
}
test('the record row and B5 include an empty attach', () => emptyAttachDesign(false));
test('seeded change-only record wording is refused', () => assert.rejects(emptyAttachDesign(true)));

async function omitAtStart(seed) {
  const line = (await readFile('game/web/worker.mjs', 'utf8')).split('\n').find(line => line.includes('for (const name of OMITTED_PUBLICATIONS)'));
  const shapes = { tuple: { record: [['0', 'U32']] }, detail: { variants: [[0, 'Value', [['count', 'U32']]]] }, nested: { seq: { option: { record: [['0', 'U32']] } } }, plain: { record: [['count', 'U32']] } };
  const omitted = Object.entries(shapes).filter(([, shape]) => publication(shape).plain === null).map(([name]) => name);
  const sent = [];
  new Function('OMITTED_PUBLICATIONS', 'put', 'invoke', `const EMBED = true, bridge = 1, options = { bridge: [true, false, true] }, encode = value => value; ${line}`)(seed ? [] : omitted, name => sent.push(name), name => assert.equal(name, 'bridge_omit'));
  assert.deepEqual(sent, ['tuple', 'detail', 'nested'], 'the worker omits exactly the manifest non-plain shapes before taking publications');
  new Function('OMITTED_PUBLICATIONS', 'put', 'invoke', `const EMBED = true, bridge = 1, options = { bridge: [true, false, false] }, encode = value => value; ${line}`)(omitted, () => assert.fail('raw callbacks retain non-plain values'), () => {});
}
test('worker startup excludes every structural non-plain form', () => omitAtStart(false));
test('seeded missing worker exclusions are refused', () => assert.rejects(omitAtStart(true)));

// A whole packet can schedule a record before the start rejects: that record is not delivered, and
// each packet's credit is returned, so a worker that outlives the failure is not left holding one.
async function failedStart(seed) {
  let source = (await readFile('game/web/embed.mjs', 'utf8')).replace(/^import .*$/gm, '').replace('export function mount', 'function mount');
  if (seed) source = source.replace('if (failed) return credit();', '');
  const frames = [], records = [], errors = [];
  let rejectOpen, onPacket, credits = 0;
  const open = (canvas, options) => { onPacket = options.onPacket; return new Promise((_, reject) => { rejectOpen = reject; }); };
  const mount = new Function('open', 'publications', 'publication', 'requestAnimationFrame', `${source}; return mount;`)(open, { count: 'U32' }, () => ({ convert: value => value }), frame => frames.push(frame));
  const handle = mount({}, { onRecord: record => records.push(record), onError: reason => errors.push(reason) });
  onPacket([['count', 7, false]], () => credits++, { history: 1, complete: true });
  rejectOpen(Error('no adapter'));
  assert.equal(await handle.ready.catch(() => 'rejected'), 'rejected');
  for (const frame of frames.splice(0)) frame();
  onPacket([['count', 8, false]], () => credits++, { history: 1, complete: true });
  for (const frame of frames.splice(0)) frame();
  assert.deepEqual(records, [], 'no record after a start that failed');
  assert.equal(credits, 2, 'each packet credit is returned');
  assert.deepEqual(errors, ['Error: no adapter']);
  assert.equal(handle.post('late'), false);
}
test('a start that fails delivers no record and returns each packet credit', () => failedStart(false));
test('seeded delivery after a failed start is refused', () => assert.rejects(failedStart(true), /no record after a start that failed/));
