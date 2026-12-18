import assert from 'node:assert/strict';
import { test } from 'bun:test';
import { ledger, assertLedger, compareLedger, stripNames, assertNoOrderedMap } from '../build-ledger.mjs';

const u = n => n < 128 ? [n] : [(n & 127) | 128, ...u(n >>> 7)];
const section = (id, bytes) => [id, ...u(bytes.length), ...bytes];
const string = s => [...u(s.length), ...Buffer.from(s)];
const names = ['exact_game_core::present::run', '<alloc::vec::Vec<exact_game_core::Thing>>::push'];
const wasm = Buffer.from([
  0, 97, 115, 109, 1, 0, 0, 0,
  ...section(1, [1, 96, 0, 0]),
  ...section(3, [2, 0, 0]),
  ...section(5, [1, 0, 1]),
  ...section(10, [2, 2, 0, 11, 2, 0, 11]),
  ...section(11, [1, 0, 65, 0, 11, 3, 65, 66, 67]),
  ...section(0, [...string('name'), ...section(1, [2, ...names.flatMap((n, i) => [i, ...string(n)])])]),
]);

test('the ledger accounts for each shipped byte and groups by defining path', () => {
  assert(WebAssembly.validate(wasm));
  const got = ledger(wasm);
  assert.equal(got.rows['code/exact-game-core/present'], 2);
  assert.equal(got.rows['code/alloc/vec'], 2);
  assert.equal(got.rows['data/11'], 3);
  assert.equal(got.rows['framing/10'], 5);
  assert.equal(got.rows['framing/11'], 8);
  assert.equal(got.total, stripNames(wasm).length);
  assert.equal(got.functions.length, 2);
  assert.deepEqual(got.functions.map(f => f.name), names);
  assertLedger(got, stripNames(wasm));
});

test('the byte acceptance refuses missing, duplicated and miscounted bytes', () => {
  for (const mutate of [
    l => { delete l.rows['data/11']; },
    l => { l.rows.duplicate = l.rows['code/alloc/vec']; },
    l => { l.total++; },
    l => { l.rows['framing/10']++; },
  ]) {
    const got = ledger(wasm);
    mutate(got);
    assert.throws(() => assertLedger(got, stripNames(wasm)), /ledger/);
  }
});

test('comparison includes removed rows and refuses a ledger from another format', () => {
  const now = ledger(wasm), before = structuredClone(now);
  before.rows['code/alloc/vec'] += 3;
  before.rows['code/exact-game-post'] = 7;
  before.total += 10;
  const diff = compareLedger(now, before);
  assert.deepEqual(diff, { total: -10, rows: { 'code/alloc/vec': -3, 'code/exact-game-post': -7 } });
  assert.throws(() => compareLedger(now, { ...before, version: 0 }), /version/);
  assert.throws(() => compareLedger(now, { ...before, total: before.total + 1 }), /ledger row sum/);
  assert.deepEqual(compareLedger(now, null), null);
  assert.throws(() => compareLedger(now, undefined, 'nightly', 'bun game/web/build.mjs --game a --record'), /no recorded ledger for nightly; fix: run bun game\/web\/build\.mjs --game a --record, which records this delivery's/);
});

test('an empty module has only its header and no invented function', () => {
  const empty = wasm.subarray(0, 8), got = ledger(empty);
  assert.deepEqual(got.rows, { header: 8 });
  assert.deepEqual(got.functions, []);
  assertLedger(got, empty);
});

test('the delivery refuses any standard ordered map instantiation', () => {
  assertNoOrderedMap(ledger(wasm).functions);
  const seeded = [...ledger(wasm).functions, { name: 'alloc::collections::btree::map::BTreeMap<i32, u32>::insert', bytes: 9 }];
  assert.throws(() => assertNoOrderedMap(seeded), /ordered map.*exact_game_core::data::OrderedMap\b/);
});
