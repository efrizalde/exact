import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { inspectWasm } from '../../gpu/ring/tests/wasm-bytes.mjs';

/** Rust symbol names in the form used by the page's link checks. */
export function demangle(names) {
  if (!names.length) return [];
  const gnu = spawnSync('c++filt', ['--version'], { encoding: 'utf8' }).stdout?.startsWith('GNU');
  return execFileSync('c++filt', gnu ? ['-i'] : [], {
    input: names.join('\n') + '\n', encoding: 'utf8', maxBuffer: 1 << 28,
  }).trimEnd().split('\n');
}

/** Removes custom sections, including names, from the delivered module. */
export function stripNames(bytes) {
  let at = 8;
  const chunks = [bytes.subarray(0, at)];
  while (at < bytes.length) {
    const begin = at, id = bytes[at++];
    let length = 0, shift = 0, byte;
    do {
      byte = bytes[at++];
      length += (byte & 127) * 2 ** shift;
      shift += 7;
    } while (byte & 128);
    at += length;
    assert(at <= bytes.length, 'wasm section length');
    if (id !== 0) chunks.push(bytes.subarray(begin, at));
  }
  return Buffer.concat(chunks);
}

/** Defining paths keep generic arguments in the symbol list, never in the crate row. */
export function definingPath(name) {
  const parts = name.match(/^<?([a-z_][a-z_0-9]*)::([a-z_][a-z_0-9]*)?/);
  if (!parts) return name.includes('::') ? 'code/other' : 'code/exports';
  const crate = parts[1].replaceAll('_', '-');
  return `code/${crate}${parts[1] === 'exact_game_core' || !parts[1].startsWith('exact_') ? '/' + (parts[2] ?? 'root') : ''}`;
}

/** Raw bodies, data and framing sum to shipped bytes; surviving names cannot attribute merged or inlined origins. */
export function ledger(named, accounting = inspectWasm(named), names) {
  names ??= demangle(accounting.functions.map(f => f.name));
  assert.equal(names.length, accounting.functions.length, 'ledger function names');
  const rows = { header: 8 }, functions = accounting.functions.map((f, i) => ({ name: names[i], bytes: f.bytes }));
  for (const f of functions) {
    const path = definingPath(f.name);
    rows[path] = (rows[path] ?? 0) + f.bytes;
  }
  for (const [id, bytes] of Object.entries(accounting.sections)) {
    if (id.startsWith('custom:')) continue;
    if (id === '10') rows['framing/10'] = bytes - accounting.codeBodies;
    else if (id === '11') {
      rows['data/11'] = accounting.dataBytes;
      rows['framing/11'] = bytes - accounting.dataBytes;
    }
    else rows[`section/${id}`] = bytes;
  }
  const shipped = stripNames(named), result = { version: 1, total: shipped.length, rows, functions };
  assertLedger(result, shipped);
  return result;
}

/** Refuses incomplete or overlapping byte accounting against the artifact on disk. */
export function assertLedger(value, wasm) {
  assert.equal(value.version, 1, 'ledger version');
  assert(Object.values(value.rows).every(n => Number.isSafeInteger(n) && n >= 0), 'ledger rows');
  assert.equal(Object.values(value.rows).reduce((a, b) => a + b, 0), value.total, 'ledger row sum');
  assert.equal(value.total, wasm.length, 'ledger Wasm size');
}

/** Signed raw-byte changes include rows removed since the last recorded delivery; a delivery with no reference is refused. */
export function compareLedger(now, before, kind, command = 'the page\'s build with --record') {
  assert(before || !kind, `no recorded ledger for ${kind}; fix: run ${command}, which records this delivery's`);
  if (!before) return null;
  assert.equal(before.version, now.version, 'ledger version');
  for (const value of [now, before]) assertLedger(value, { length: value.total });
  const rows = {};
  for (const key of [...new Set([...Object.keys(now.rows), ...Object.keys(before.rows)])].sort()) {
    const delta = (now.rows[key] ?? 0) - (before.rows[key] ?? 0);
    if (delta) rows[key] = delta;
  }
  return { total: now.total - before.total, rows };
}

export const orderedMapHint = 'fix: use the shared engine index via exact_game_core::data::OrderedMap';
export function assertNoOrderedMap(functions) {
  assert(!functions.some(f => f.name.includes('alloc::collections::btree')), `delivery retains a standard ordered map; ${orderedMapHint}`);
}
