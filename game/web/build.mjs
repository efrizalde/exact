import { assertBunVersion } from './bun-pin.mjs';
import assert from 'node:assert/strict';
import { copyFile as copyDisk, lstat, mkdir, readFile, readdir, realpath, rename, rm, stat, statfs, writeFile as writeDisk } from 'node:fs/promises';
import { basename, dirname, isAbsolute, join, posix, relative, resolve, sep } from 'node:path';
import { homedir } from 'node:os';
import { brotliCompressSync, gzipSync } from 'node:zlib';
import { inspectWasm } from '../../gpu/ring/tests/wasm-bytes.mjs';
import { assertNoPost } from '../post/tests/linked.mjs';
import { demangle, stripNames, ledger, compareLedger, assertNoOrderedMap, orderedMapHint } from './build-ledger.mjs';
import { placeStart } from './head.mjs';
import { publication } from './plain.mjs';
import { assertNoDevelopment } from './development-scan.mjs';
import { checkContent, commandsFrom } from '../dev/content.mjs';
import { pageHeaders, placeOf, seedHeld, withPageContent } from '../dev/place.mjs';

assertBunVersion();
const { rolldown } = await import('./bundler-pin.mjs');
const { parseAst } = await import('rolldown/parseAst');
const { minifySync, Visitor } = await import('rolldown/utils');
export const { CEILING, TIERS, LINKED, games, selectGame, readPage, pageSeams, assertTierLinks, embedSource } = await import('./pages.mjs');
export const NIGHTLY = 'nightly-2026-08-21';
export const NIGHTLY_CARGO = ['-Zbuild-std=std,panic_abort', '-Zbuild-std-features=optimize_for_size'];
export const NIGHTLY_RUSTC = ['-Zunstable-options', '-Cpanic=immediate-abort', '-Zlocation-detail=none'];
export const sourcePathFlags = sysroot => [[homedir(), '/home'], [resolve('.'), '/src'], [sysroot, '/rust/sysroot']].map(([a, b]) => `--remap-path-prefix=${a}=${b}`);
import { pageWasm } from '../scripts/artifact.mjs';
import { optimizeWasm, OPTIMIZER_VERSION, ownCopy, resolveOptimizer } from '../scripts/optimizer.mjs';
export { optimizeWasm, OPTIMIZER_VERSION, assertOptimizerVersion } from '../scripts/optimizer.mjs';
import { assertDeviceExports, assertNoDeviceRules, assertOneCallDriver } from './tests/devices.mjs';
const named = 'fix: pass --toolchain stable or --toolchain nightly-YYYY-MM-DD, or set EXACT_GAME_WEB_TOOLCHAIN to one';
export function selectToolchain(argv, env) {
  const at = argv.indexOf('--toolchain');
  const name = at >= 0 ? argv[at + 1] : 'EXACT_GAME_WEB_TOOLCHAIN' in env ? env.EXACT_GAME_WEB_TOOLCHAIN : NIGHTLY;
  if (name === 'stable') return { name, nightly: false, kind: 'stable' };
  if (/^nightly(-\d{4}-\d{2}-\d{2})?$/.test(name ?? '')) return { name, nightly: true, kind: 'nightly' };
  throw Error(`toolchain ${JSON.stringify(name ?? '')} is neither stable nor a nightly; ${named}`);
}
export const toolchainEnv = (toolchain, { RUSTUP_TOOLCHAIN: _, ...native }) =>
  ({ native, wasm: toolchain.nightly ? { ...native, RUSTUP_TOOLCHAIN: toolchain.name } : native });
export const assertSeed = (seed, known) =>
  assert(known.includes(seed), `--seed ${JSON.stringify(seed ?? '')} names no seeded failure; fix: name one of ${known.join(', ')}`);
export function assertToolchainsAgree(miriUnit, cargoCheck) {
  const miri = miriUnit.match(/rustup run (nightly-[\d-]+) /)?.[1], web = cargoCheck.match(/WEB_TOOLCHAIN = '([^']+)'/)?.[1];
  assert.deepEqual({ miri, web }, { miri: NIGHTLY, web: NIGHTLY }, `the pinned nightly differs; fix: name ${NIGHTLY} in all three, or move all three together`);
}
const RECORD = 'game/web/bytes-recorded.json';
export const recordKindFor = (game, kind) => kind && (game.record?.[kind] || `${game.name}-${kind}`);
export function recordedRow(records, kind, command, file = RECORD) {
  const row = records[kind];
  assert(row, `${file} has no "${kind}" row; fix: run ${command}, which records this reading as its row`);
  assert(Number.isInteger(row.total) && row.total > 0 && Array.isArray(row.grow), `the ${kind} row of ${file} needs a positive integer total and a grow list`);
  assert(row.tierAllowance === undefined || allowanceValid(row.tierAllowance), `the ${kind} tierAllowance needs whole kibibytes and a reason; fix: write "tierAllowance": {"bytes": <a multiple of 1024>, "for": "what exceeds the tier"}`);
  for (const g of row.grow) assert(Number.isInteger(g.bytes) && g.bytes > 0 && typeof g.for === 'string' && g.for.trim(), `a ${kind} grow entry needs a positive integer of bytes and a sentence: ${JSON.stringify(g)}`);
  return row;
}
/** The brotli total only falls and stays under its reached ceiling; growth says what it buys.
 * `SLACK` covers checkout-path differences in symbol hashes. A row over its tier states a fixed
 * `tierAllowance` in whole kibibytes with its reason; its tier's limit is the ceiling, that and `SLACK`. */
export const SLACK = 512;
const allowanceValid = a => Number.isInteger(a?.bytes) && a.bytes > 0 && a.bytes % 1024 === 0 && typeof a.for === 'string' && !!a.for.trim();
export const tierLimit = (ceiling, row) => ceiling + (row?.tierAllowance?.bytes ?? 0) + SLACK;
export function assertRecorded(bytes, row, kind, ceiling = CEILING, allowance = 0, file = RECORD) {
  const limit = row.total + row.grow.reduce((n, g) => n + g.bytes, 0);
  const room = allowance ? `${allowance} are allowed for the page's optional parts, and ${SLACK} for where the tree is checked out` : `${SLACK} are allowed for where the tree is checked out`;
  assert(bytes <= limit + allowance + SLACK, `the ${kind} delivery is ${bytes} bytes under brotli, ${bytes - limit} over its record of ${limit} (${room}); fix: remove the bytes, or add {"bytes": ${bytes - limit}, "for": "what they buy"} to ${kind}.grow in ${file}`);
  assert(bytes >= limit - 1024, `the ${kind} delivery is ${bytes} bytes under brotli, ${limit - bytes} under its record of ${limit}; fix: write "total": ${bytes}, "grow": [] for ${kind} in ${file}`);
  const over = bytes - tierLimit(ceiling, row);
  assert(over <= 0, `the ${kind} delivery is ${bytes} bytes under brotli, ${over} byte${over === 1 ? '' : 's'} over its tier's limit: the ceiling of ${ceiling}${row.tierAllowance ? `, its tierAllowance of ${row.tierAllowance.bytes}` : ''} and ${SLACK} for where the tree is checked out; fix: remove the bytes`);
}
export const deliveryRefusalMarkers = [
  ['unsupported save version', "the save's format is version"],
  ['bad argument', 'encode game arguments'],
  ['past tick input', 'stamp it with a tick that has not run'],
  ['draw beyond geometry', 'draw a range inside the geometry registered'],
  ['geometry vertices', 'pass whole vertices of the layout'],
  ['integer atlas refusal', 'pass four bytes a pixel'],
  ['float radius refusal', 'must be positive'],
  ['collide shear refusal', "scale a collider's chain"],
  ['kinematic pairs refusal', 'raise `Limits::PAIRS`'],
  ['steer rotation refusal', 'normalize the rotation before steering'],
  ['camera bounds refusal', 'bounds require camera rotation'],
  ['audio batch refusal', 'a batch is missing'],
  ['audio ratio refusal', 'is a finite ratio from 0 up to 256'],
  ['unlisted effect refusal', 'to its Post registration'],
];
/** A marker for each piece of three words or more between a store fallback refusal's arguments, so a delivery that keeps any piece of one is refused. */
export const storeRefusalMarkers = source => Object.entries(refusalTable(source, 6)).flatMap(([code, { template }]) => template.split(/\{\w+\}/).filter(piece => (piece.match(/[a-z]+/g) ?? []).length >= 3).map(piece => [`store fallback ${code} refusal`, piece]));
export function assertNoRefusalSentences(wasm, markers = deliveryRefusalMarkers) {
  const found = markers.filter(([, text]) => wasm.includes(Buffer.from(text))).map(([name]) => name);
  assert.deepEqual(found, [], `delivery wasm retains refusal sentences: ${found.join(', ')}`);
}
export const DESCRIPTIVE = [/(?:^|[<\s])exact_game_core::authoring::describe(?:d::|::|$)/, /(?: as exact_game_data::Data>|^exact_game_data::Data)::about(?:::|$)/];
export const DESCRIBED = Buffer.from('exact-described\x7f', 'latin1');
export function assertNothingDescriptive(names, wasm) {
  const found = [...new Set(names.filter(n => DESCRIPTIVE.some(p => p.test(n))))];
  if (wasm?.includes(DESCRIBED)) found.push('the data of a type\'s notes for tools (its marker)');
  assert.deepEqual(found, [], `a delivery holds the authoring description: ${found.join(', ')}; fix: call \`authoring::describe\` from a native program alone, and walk an \`Authored\` list in a delivery with a \`Listing\` that takes no name or shape`);
}
export function assertNoNames(wasm, names, held, toolchain = 'release') {
  const found = [...new Set(Object.values(names))].filter(name => name.length >= 4 && wasm.includes(Buffer.from(name))).sort();
  const added = found.filter(name => !held.includes(name)), removed = held.filter(name => !found.includes(name)).sort();
  let message = `Checked ${toolchain} Wasm against the list in namesHeld. Added ${JSON.stringify(added)}, removed ${JSON.stringify(removed)}.`;
  if (added.length) {
    const extra = added[0], at = wasm.indexOf(extra), end = at + Buffer.byteLength(extra);
    const boundary = /[\p{C}\p{Zl}\p{Zp}\uFFFD]/u;
    const left = wasm.toString('utf8', Math.max(0, at - 32), at).split(boundary).at(-1);
    const right = wasm.toString('utf8', end, end + 32).split(boundary)[0];
    const match = `${JSON.stringify(extra)} at byte ${at}`, near = `${match} near ${JSON.stringify(left + extra + right)}.`;
    if (/[_\p{ID_Start}]\p{ID_Continue}*::$/u.test(left)) message += ` ${near} This looks like a Rust path. fix: give custom looks a public name with Registrar::named_look or use data::shown for a diagnostic name`;
    else if (left || right) message += ` ${near} This can be a substring of game text. fix: reword a matching label or use data::shown for a diagnostic name`;
    else message += ` delivery wasm holds names the sidecar owns: ${match}. fix: use data::shown for a type name`;
  } else message += ' fix: remove stale or duplicate entries from namesHeld and keep it sorted';
  assert.deepEqual(found, held, message);
}
export const AUDIO_LIST = 'exact-game-audio::exact_game_audio', POST_LISTS = 'exact-game-post::', HEARD_SET = /^<exact_game_audio::sound::heard::Heard>::set\b/;
const hasPost = sidecar => Object.values(sidecar).some(name => name.startsWith(POST_LISTS));
export const frameMipCommands = names => names.some(name => /(?:Registrar>?::mip_(?:array|texture)\b|Renderer>?::write_layer_mip)/.test(name));
export const frameComputeCommands = names => names.some(name => /(?:Registrar>?::(?:compute_pipeline|storage_texture|mip_view)|Renderer>?::(?:compute_pass|read_buffer)|::compute_histogram_pass\b)/.test(name));
export const wireMode = (source, reading) => source.replace(/const strict = .+; let offset = 0;/, `const strict = ${reading}, sizing = false, reading = ${reading}; let offset = 0;`).replace('function encode(value, shape, bytes)', reading ? 'function encode(value, shape, bytes)' : 'function encode(value, shape)');
export const soundGate = (source, sounds, assets = false, embed = false, bridge = false, gamepad = false, osText = false) => `const SOUND = ${sounds}, ASSETS = ${assets}, EMBED = ${embed}, BRIDGE = ${bridge}, GAMEPAD = ${gamepad}, OS_TEXT = ${osText};\n${source}`;
export function startEarly(html, say = reason => console.error(`the page's head is not read with confidence (${reason}), so its worker starts at open; fix: end what the head leaves open`), place = placeStart) {
  const { at, unsure, missingCharset } = place(html);
  assert(!missingCharset, 'the page head has no <meta charset="utf-8"> as its first encoding declaration. Start the head with one UTF-8 declaration and remove duplicates.');
  if (unsure) return (say(unsure), html);
  return `${html.slice(0, at)}<link rel="modulepreload" href="./host.mjs"><script data-worker>{const s=document.currentScript,u=new URL('./worker.mjs',document.baseURI).href,w=s.worker=new Worker(u,{type:'module'});w.url=u;w.onerror=e=>{e.preventDefault();w.failed=e};const h=()=>{s.worker?.terminate();delete s.worker};s.end=()=>removeEventListener('pagehide',h);addEventListener('pagehide',h)}</script>${html.slice(at)}`;
}
export const marked = (code, enabled = true) => code.replace(/\bMARKS\b/g, String(enabled));
export const CHECK_ONLY = { exports: ['sound_hold', 'sound_rewind', 'sound_confirm', 'drift_hash', 'adopt_staged', 'probe_fork', 'forked_save', 'commit_staged', 'save_with_content', 'reconcile_actions', 'holding_actions'], proof: 'exact_scenario_', messages: ['rollback'] };
export function assertNoCheckOnly(exports, code) {
  const found = [...CHECK_ONLY.exports.filter(n => exports.includes(n) || code.includes(n)), ...exports.filter(n => n.startsWith(CHECK_ONLY.proof)), ...(code.includes(CHECK_ONLY.proof) ? [`the proof's ${CHECK_ONLY.proof} exports`] : []), ...CHECK_ONLY.messages.filter(m => new RegExp(`['"\`]${m}['"\`]|\\b${m}:`).test(code)), ...(/\bperformance\.mark\b|\bMARKS\b/.test(code) ? ['the start\'s timing marks'] : [])];
  assert.deepEqual(found, [], `a delivery holds what a check build alone may: ${found.join(', ')}; fix: export test and architecture hooks only in their check builds`);
}
export const protocolOf = (table, capabilities = []) => Object.fromEntries(Object.entries(table)
  .filter(([, row]) => !row['@capability'] || capabilities.includes(row['@capability'])).map(([name, { '@capability': _, ...fields }]) => [name, Object.fromEntries(Object.entries(fields).map(([key, kind]) => [key, typeof kind === 'string' ? kind : capabilities.reduce((value, cap) => kind[cap] ?? value, kind.default)]))]));
export function assertHeard(game, names, exports) {
  const registered = Object.values(names).includes(AUDIO_LIST);
  assert(!registered || exports.includes('sound_new'), `${game} registers sound (exact_game_audio::list()) and its wasm exports no sound hook, so it would play nothing; fix: add exact_game_web_sound::export!(<the game's sounds>); beside exact_game_web::export!`);
  return registered;
}
function floatFormattingHint(wasm, functions) {
  const panic = 'min > max, or either was NaN';
  const clamp = functions.find(f => /^(?:core::)?(?:<f32>|<f64>|f32|f64|f32::<impl f32>|f64::<impl f64>)::clamp(?:$|::h[0-9a-f]+$)/.test(f.name));
  const clues = [];
  if (wasm?.includes(Buffer.from(panic))) clues.push(`Found Rust clamp panic text "${panic}".`);
  if (clamp) clues.push(`Linked ${clamp.name} (${clamp.bytes} bytes).`);
  const format = 'check format!, assert!, assert_eq! and panic! for float arguments. Use static messages in release Wasm or format the values on the host';
  if (!clues.length) return `fix: ${format}`;
  return `${clues.join(' ')} fix: check f32::clamp or f64::clamp with runtime bounds. Use assert!(min <= max, "invalid bounds") and compare the value to each bound as in game/web/README.md. Also ${format}`;
}
export function assertKindCeilings(kinds, allow = {}, wasm, functions = []) {
  const errors = [];
  for (const [kind, limit, hint] of [
    ['ordered map', allow.ordered ?? 12_000, orderedMapHint],
    ['slice sort', allow.sort ?? 9_000, 'fix: check sort_unstable_by_key and sort_by_key. Try exact_game_core::data::shared_sort_by with a comparator or shared_sort_by_key with a u64 key. Both preserve tie order. For small bounded lists, try ordered insertion or reuse a sorted index'],
    ['float formatting', allow.float ?? 0],
  ]) {
    const bytes = kinds[kind]?.bytes ?? 0;
    if (bytes <= limit) continue;
    errors.push(`${kind} function bodies are ${bytes} bytes; the ceiling is ${limit}. ${hint ?? floatFormattingHint(wasm, functions)}`);
    const largest = functions.filter(f => functionKind(f.name) === kind)
      .sort((a, b) => b.bytes - a.bytes).slice(0, 3);
    for (const f of largest) errors.push(`  ${f.bytes} bytes  ${f.name}`);
  }
  if (errors.length) assert.fail(errors.join('\n'));
}
export const refusalSources = game => [
  ['game/data/src/refusal.rs', 8], ['game/session/src/refusal.rs', 77], ['game/2d/src/refusal.rs', 38],
  ['game/render-core/src/refusal.rs', 74], ['game/collide/src/refusal.rs', 18], ['game/kinematic/src/refusal.rs', 8],
  ['game/steer/src/refusal.rs', 18], ['game/camera/src/refusal.rs', 21], ['game/clips/src/refusal.rs', 45], ['game/replay/src/refusal.rs', 119],
  ['game/store/src/lending.rs', 1], ['game/store/src/refusal.rs', 6], ['game/core/src/scratch.rs', 1], ['game/core/src/present/scopes.rs', 5], ['game/core/src/content.rs', 10], ['game/scene/src/refusal.rs', 18], ['game/input/src/refusal.rs', 3], ['game/input/src/errors.rs', 8], ['game/mesh/src/refusal.rs', 1],
  ['game/core/src/save/migration.rs', 2], ['game/render-core/src/lit.rs', 2],
  ['game/core/src/development.rs', 2],
  ...(game.store ? [['game/durable/src/refusal.rs', 4]] : []), ...(game.devices ? [['game/session/src/devices.rs', 11]] : []),
  ...(game.refusals ? [[join(game.dir, game.refusals.file), game.refusals.count]] : []), ['game/audio/src/refusal.rs', 34],
];
export const refusalCheckSources = game => refusalSources({ ...game, store: game.store ?? {} });
export function refusalTable(source, expected = 14) {
  const rows = [...source.matchAll(/(\w+)\(([^)]*)\) = "(E\d{4})": "((?:[^"\\\n]|\\.)+)";/g)];
  assert.equal(rows.length, expected, `expected ${expected} refusals, found ${rows.length}`);
  assert.equal(new Set(rows.map(r => r[3])).size, rows.length, 'refusal codes are unique');
  return Object.fromEntries(rows.map(([, , args, code, template]) => [code, {
    template: JSON.parse(`"${template}"`),
    arguments: args.trim() ? args.split(',').map(a => a.trim().split(':')[0].trim()) : [],
  }]));
}
export function assertNoDeliveryQueue(game, names) {
  const found = names.filter(name => name.includes('exact_game_session::deliver::'));
  assert.deepEqual(found, [], `${game} makes no reader and its wasm links the delivery queue (${found.length} functions); fix: reach the queue only from Session::reader`);
}
export function withoutGate(source, gate) {
  const out = source.replace(new RegExp(`(?:const|let) \\w+ = ${gate}\\b[^;]*;\\s*`, 'g'), '').replace(new RegExp(`if \\(${gate}\\b[^)]*\\) [^;]*;\\s*`, 'g'), '').replace(new RegExp(`\\b${gate} && [^;]*;\\s?`, 'g'), '').replace(new RegExp(`\\b${gate} \\? \\{[^}]*\\} : `, 'g'), '');
  assert(!new RegExp(`(?<!\`)\\b${gate}\\b(?!\`)`).test(out), `an engine ${gate} gate has no deletable form; fix: write it as a guarded call, statement, value or object`);
  return out;
}
export const withoutSound = source => withoutGate(source, 'SOUND');
export function withoutAssets(source) {
  const out = source.replace(/if \(ASSETS\) ([^;]+);\s*else \{ ([^}]*) \}/g, '$2').replace(/if \(ASSETS\) [^;]+;\s*/g, '').replace(/const assets = ASSETS && [^;]+;\s*/g, '').replace(/const (\w+) = ASSETS \? ([^;]+) : ([^;]+);/g, 'const $1 = $3;').replace(/\bASSETS \? \{[^}]*\} : /g, '');
  assert(!/(?<!`)\bASSETS\b(?!`)/.test(out), 'an engine ASSETS gate has no deletable form; fix: write it as a guarded statement, value or object');
  return out;
}
const disabledFlag = flag => function value(node) {
  if (node?.type === 'Identifier' && node.name === flag) return false;
  if (node?.type === 'UnaryExpression' && node.operator === '!' && value(node.argument) !== undefined) return !value(node.argument);
  if (node?.type === 'LogicalExpression') {
    const a = value(node.left), b = value(node.right);
    if (node.operator === '&&' && (a === false || b === false)) return false;
    if (node.operator === '||' && (a === true || b === true)) return true;
  }
};
/** Deletes engine-only embed branches before any authored text is inserted. */
export const withoutEmbed = source => withoutFlag(source, 'EMBED');
/** Deletes opt-in GPU feature branches and helpers guarded by `flag` and optional `/* TAG * /` blocks. */
function withoutFlag(source, flag, tag) {
  if (tag) source = source.replace(new RegExp(`/\\* ${tag} \\*/[\\s\\S]*?/\\* ${tag}_END \\*/\\s*`, 'g'), '');
  if (!flag) return source;
  const edits = [];
  const value = disabledFlag(flag);
  const walk = node => {
    if (!node || typeof node !== 'object') return;
    if (tag && node.type === 'ExportNamedDeclaration' && node.declaration?.declarations?.some(d => d.id.name === flag)) return edits.push([node.start, node.end, `export const ${flag} = false;`]);
    const test = node.type === 'IfStatement' || (tag && node.type === 'ConditionalExpression') ? value(node.test) : undefined;
    if (test === false) return edits.push([node.start, node.end, node.alternate ? source.slice(node.alternate.start, node.alternate.end) : '']);
    if (tag && test === true) return edits.push([node.start, node.end, source.slice(node.consequent.start, node.consequent.end)]);
    const folded = tag ? undefined : value(node);
    if (folded !== undefined) return edits.push([node.start, node.end, String(folded)]);
    if (tag && node.type === 'LogicalExpression') {
      const a = value(node.left), b = value(node.right);
      if (node.operator === '&&' && (a === false || b === false)) return edits.push([node.start, node.end, 'false']);
      if ((node.operator === '&&' && a === true) || (node.operator === '||' && a === false)) return edits.push([node.start, node.end, source.slice(node.right.start, node.right.end)]);
      if (node.operator === '||' && b === false) return edits.push([node.start, node.end, source.slice(node.left.start, node.left.end)]);
    }
    for (const child of Object.values(node)) if (Array.isArray(child)) child.forEach(walk); else if (child && typeof child === 'object') walk(child);
  };
  walk(parseAst(source));
  for (const [start, end, text] of edits.sort((a, b) => b[0] - a[0])) source = source.slice(0, start) + text + source.slice(end);
  return source;
}
/** Resolves whether GPU timestamp queries are enabled for a web build. */
export function resolveTimestamps(game, development, argv = []) {
  const on = argv.lastIndexOf('--timestamps'), off = argv.lastIndexOf('--no-timestamps');
  return on !== off ? on > off : typeof game.timestamps === 'boolean' ? game.timestamps : development;
}
export const withoutWarmup = source => withoutFlag(source, null, 'WARMUP');
export function withoutTimestamps(source) {
  const out = withoutFlag(source, 'gpuTimestamps', 'TIMESTAMPS');
  assert(!/timestamp-query|createQuerySet|resolveQuerySet|timestampWrites/.test(out), 'a timestamps gate was not removed; fix: guard timestamp code behind gpuTimestamps');
  return out;
}
export function withoutCompute(source, checkRing = true) {
  const out = withoutFlag(source, 'computeCommands', 'COMPUTE');
  if (checkRing) assert(!/createComputePipelineAsync|beginComputePass|dispatchWorkgroups|BufferReadback|CreateTextureViewMip|StorageReadWrite|STORAGE_BINDING/.test(out), 'a compute gate was not removed; fix: guard compute code behind computeCommands');
  else assert(!/STORAGE_BINDING|commandReaders\[3[1-9]\]/.test(out), 'a compute reader gate was not removed; fix: guard compute readers behind computeCommands');
  return out;
}
/** Declares gates before authored seams, retaining each deletion-equivalent variant. */
export function gateSeams(sources, game, sound, assets, bridge = false, warmup = false) {
  for (const id of ['./worker.mjs', './ring/ring.mjs']) {
    if (!warmup && sources[id]) sources[id] = withoutWarmup(sources[id]);
  }
  const bare = { sound: {}, assets: {}, embed: {}, gamepad: {}, osText: {}, timestamps: {} }, names = ['./host.mjs', './worker.mjs'], osText = !!game.osText;
  for (const name of names) {
    bare.sound[name] = soundGate(withoutGate(sources[name], 'SOUND'), false, assets, !!game.embed, bridge, !!game.gamepad, osText);
    bare.assets[name] = soundGate(withoutAssets(sources[name]), sound, false, !!game.embed, bridge, !!game.gamepad, osText);
    bare.embed[name] = soundGate(withoutEmbed(sources[name]), sound, assets, false, bridge, !!game.gamepad, osText);
    bare.gamepad[name] = soundGate(withoutGate(sources[name], 'GAMEPAD'), sound, assets, !!game.embed, bridge, false, osText);
    bare.osText[name] = soundGate(withoutGate(sources[name], 'OS_TEXT'), sound, assets, !!game.embed, bridge, !!game.gamepad, false);
    bare.timestamps[name] = soundGate(withoutTimestamps(sources[name]), sound, assets, !!game.embed, bridge, !!game.gamepad, osText);
    sources[name] = soundGate(sources[name], sound, assets, !!game.embed, bridge, !!game.gamepad, osText);
  }
  for (const variant of [sources, ...Object.values(bare)]) pageSeams(variant, game);
  for (const kind of Object.keys(bare)) for (const name of names) bare[kind][name] = [sources[name], bare[kind][name]];
  if ('./ring/ring.mjs' in sources) bare.timestamps['./ring/ring.mjs'] = [sources['./ring/ring.mjs'], withoutTimestamps(sources['./ring/ring.mjs'])];
  bare.compute = {};
  if ('./ring/ring.mjs' in sources) bare.compute['./ring/ring.mjs'] = [sources['./ring/ring.mjs'], withoutCompute(sources['./ring/ring.mjs'])];
  if ('./ring/command-reader.mjs' in sources) bare.compute['./ring/command-reader.mjs'] = [sources['./ring/command-reader.mjs'], withoutCompute(sources['./ring/command-reader.mjs'], false)];
  return bare;
}
export function functionKind(name) {
  if (name.includes('alloc::collections::btree')) return 'ordered map';
  if (name.includes('core::slice::sort')) return 'slice sort';
  if (name.includes('core::num::imp::flt2dec') || name.includes('core::fmt::float')) return 'float formatting';
  if (name.includes('core::ptr::drop_glue')) return 'drop glue';
  const crate = name.match(/^<?(exact_(?:game|gpu)_\w+?)::/)?.[1];
  if (crate) return crate.replaceAll('_', '-');
  if (/(?:^|::)(?:fmt|panicking|panic|unwrap_failed|expect_failed|assert_failed)(?:::|$)|rust_(?:begin_unwind|panic)|__rg_oom/.test(name)) return 'formatting, strings and panics';
  if (/^(?:<)?(?:alloc|core)::/.test(name)) return 'standard generics';
  return 'other';
}
function normId(from, spec) {
  const id = spec.startsWith('.') && posix.join(posix.dirname(from ?? './entry'), spec);
  return id && !id.startsWith('..') ? './' + id : null;
}
export async function bundleJs(entry, sources, { minify = true, marks = false } = {}) {
  const b = await rolldown({
    input: entry, logLevel: 'silent', transform: { define: { MARKS: String(marks) } },
    plugins: [{
      name: 'virtual-game-web',
      resolveId(s, i) { const id = i ? normId(i, s) : s; return id && id in sources ? id : null; },
      load(id) { return id in sources ? sources[id] : null; },
    }],
  });
  try {
    const { output } = await b.generate({ format: 'es', minify, comments: false, entryFileNames: '[name].mjs', chunkFileNames: '[name].mjs' });
    const chunks = output.map(c => ({ file: c.fileName, code: c.code, modules: [...c.moduleIds], isEntry: c.isEntry }));
    return { main: chunks.find(c => c.isEntry), chunks };
  } finally { await b.close(); }
}
export const bundleScripts = (sources, { embed, heard, minify }) => Promise.all([
  embed ? ['./host.mjs', './embed.mjs'] : './host.mjs', './worker.mjs', ...(heard ? ['./worklet.mjs'] : []),
].map(entry => bundleJs(entry, sources, { minify })));
export function stripRingFixture(source) {
  const out = source.replace('\n  #module;\n', '\n').replace(/\n  \/\*\*[^*]*\*\/\n  async encode_fixture\([^)]*\) \{[\s\S]*?\n  \}\n/, '\n');
  assert(out !== source && !out.includes('encode_fixture') && !out.includes('fixture.wasm'), 'ring.mjs encode_fixture strip missed; fix: update stripRingFixture');
  return out;
}
export function assertWorkerWasmUrl(code, check = false) {
  assert(!code.includes('encode_fixture'), 'worker bundle retains dead ring encode_fixture path; fix: strip it when folding ring.mjs');
  const urls = [...code.matchAll(/new URL\(([^,)]*fixture\.wasm[^,)]*),\s*import\.meta\.url\)/g)].map(m => m[1]);
  assert.equal(urls.length, 1, `expected one fixture.wasm URL in worker bundle, found ${urls.length}`);
  assert(check ? urls[0].includes('../fixture.wasm') : /^['"`]\.\/fixture\.wasm['"`]$/.test(urls[0]), `wrong worker fixture.wasm URL: ${urls[0]}`);
}
export function assertMinifiedJs(file, code, emitted = [file]) {
  const literal = node => node.type === 'TemplateLiteral' && !node.expressions.length ? node.quasis[0].value.cooked : node.value;
  const checkImport = ({ source }) => assert(typeof literal(source) === 'string', `${file} contains a computed import; fix: use a literal path to a bundled module`);
  for (const { path: spec } of new Bun.Transpiler({ loader: 'js' }).scanImports(code)) {
    const target = normId('./' + file, spec)?.slice(2);
    assert(target && emitted.includes(target), `${file} contains an unbundled or external import (${spec}) outside [${emitted.join(', ')}]; fix: bundle delivery JavaScript through rolldown`);
  }
  const operand = node => node?.type === 'ChainExpression' ? operand(node.expression)
    : node?.type === 'SequenceExpression' ? operand(node.expressions.at(-1)) : node;
  const loader = (node, receiver = operand(node.object), key = node.computed ? literal(operand(node.property)) : node.property?.name) =>
    ['globalThis', 'window', 'self'].includes(receiver?.name) ? key : ['apply', 'call', 'bind'].includes(key) ? loader(receiver) : node.name;
  const browserCall = ({ callee }) => assert(loader(operand(callee)) !== 'require', `${file} calls require; fix: bundle the dependency as a browser module`);
  new Visitor({ ImportExpression: checkImport, CallExpression: browserCall }).visit(parseAst(code));
  const shrunk = minifySync(file, code, { module: true }).code;
  assert(code.length <= shrunk.length + 16, `${file} is not minified (${code.length} bytes vs ${shrunk.length} minified); fix: minify delivery JavaScript through rolldown`);
}
export function assertUnbundledDev(files, expected) {
  const missing = expected.filter(f => !files.includes(f));
  assert.deepEqual(missing, [], `development build must stay unbundled; missing: ${missing.join(', ')}`);
}
export function assertNoSubscriber(file, code, commands = []) {
  const bytes = Buffer.from(code);
  assert(!['tune/page.mjs', 'tuneFollowed', 'tune/stream'].some(mark => bytes.includes(Buffer.from(mark))), `${file} holds the tuning subscriber; fix: attach page.mjs only in the serving build`);
  assertNoDevelopment(file, bytes, commands);
}
/** Every entry is inspected without following links, including hidden and empty directories. */
async function outputEntries(root, at = '') {
  const found = [], info = await lstat(join(root, at));
  assert(!info.isSymbolicLink(), `${at || root} is a symbolic link; fix: remove the link from the delivery directory`);
  if (!info.isDirectory()) {
    assert(info.isFile(), `${at} is not a regular file; fix: remove it from the delivery directory`);
    return [[at, false]];
  }
  if (at) found.push([at, true]);
  for (const name of (await readdir(join(root, at))).sort()) found.push(...await outputEntries(root, join(at, name)));
  return found;
}
/** Checks the whole directory against this run's successful writes before reading any content. */
async function checkOutput(root, written, commands) {
  const entries = await outputEntries(root);
  for (const [name, directory] of entries.toSorted((a, b) => Number(a[1]) - Number(b[1]))) assert(directory ? [...written].some(file => file.startsWith(name + sep)) : written.has(name), `${name} was not written by this build; fix: remove it from the delivery directory`);
  for (const [name, directory] of entries) if (!directory) assertNoSubscriber(name, await readFile(join(root, name)), commands);
}
export function assertDeliveryPreserved(hostCode, workerCode, messages, hostExports, workerExports, { devices, bridge } = {}) {
  const exportsOf = code => new Set([...[...code.matchAll(/export\s*\{([^}]+)\}/g)].flatMap(m => m[1].split(',').map(s => s.trim().split(/\s+as\s+/).at(-1))), ...[...code.matchAll(/export\s+(?:async\s+)?(?:function|const|let|var|class)\s+(\w+)/g)].map(m => m[1])]);
  const strip = code => { const out = code.replace(/\{start:\{[^}]+\}(?:,[a-zA-Z_$]\w*:\{[^}]*\})+\}/, '{}'); assert(out !== code, 'protocol table not found in bundle'); return out; };
  const use = (code, k) => new RegExp(`(?<!\\.)\\.${k}\\b|[{,]\\s*${k}\\s*:|(?<!\\$)\\{\\s*${k}\\s*\\}`).test(code);
  for (const [file, code, names] of [['host.mjs', hostCode, hostExports], ['worker.mjs', workerCode, workerExports]]) {
    assertNoSubscriber(file, code);
    const got = exportsOf(code), lost = names.filter(n => !got.has(n));
    assert.deepEqual(lost, [], `${file} lost exports after minification: ${lost.join(', ')}`);
    const host = file === 'host.mjs', body = strip(code);
    // Device bindings replace the page's input requests. A bridge still sends typed messages through input.
    const rows = Object.keys(messages).filter(m => !(host && devices && !bridge && m === 'input'));
    const fields = [...new Set(rows.flatMap(m => Object.keys(messages[m])))];
    const used = m => new RegExp(`['"\`]${m}['"\`]`).test(body);
    const miss = [...rows.filter(m => !(host && m === 'reply') && !used(m)), ...fields.filter(f => !use(body, f))];
    // Physical events, bridge actions and typed sends can share a message name. Check each call separately.
    const physical = devices ? /\(['"`]device['"`],\{event:(?:[\w$]+|\{\.\.\.[\w$]+,world:[\w$]+\}),at:Number\.isFinite/ : /\(['"`]input['"`],\{kind:[\w$]+,at:/;
    if (host && !physical.test(body)) miss.push(devices ? 'device.event/at' : 'input.kind/at');
    const action = devices ? /\(['"`]device['"`],\{event:\{(?:world:[\w$]+,)?name:['"`]Action['"`][^}]*\},at:/ : /\(['"`]input['"`],\{kind:\{name:[\w$]+\?['"`]Pressed['"`][^}]*\},at:/;
    if (host && bridge && !action.test(body)) miss.push(devices ? 'action device.event/at' : 'action input.kind/at');
    if (host && bridge && !/\(['"`]input['"`],\{kind:\{name:['"`]Message['"`][^}]*\}\},at:/.test(body)) miss.push('send input.kind/at');
    const dispatch = m => body.split(new RegExp(`\\bcase\\s*['"\`]${m}['"\`]:`))[1]?.split(/\bcase\b/)[0] ?? '';
    if (!host && !/\.at\b.*?\bkind:[\w$]+\.kind\b/s.test(dispatch('input'))) miss.push('input.kind/at');
    if (!host && devices && !/\.event\b.*?\.at\b/s.test(dispatch('device'))) miss.push('device.event/at');
    const pointer = host ? /['"`]pointerWanted['"`][^;]*?\.value,[\w$]+\.world\b/ : /['"`]pointerWanted['"`],\{value:[\w$]+,world:/;
    if (messages.pointerWanted && !pointer.test(body)) miss.push('pointerWanted.value/world');
    assert.deepEqual(miss, [], `${file} lost message names or fields after minification: ${miss.join(', ')}`);
  }
}
const sizes = body => ({ raw: body.length, gzip: gzipSync(body).length, brotli: brotliCompressSync(body).length });
const summed = rows => rows.reduce((sum, b) => ({ raw: sum.raw + b.raw, gzip: sum.gzip + b.gzip, brotli: sum.brotli + b.brotli }), { raw: 0, gzip: 0, brotli: 0 });
export function bridgePublication(shape) {
  const { convert: _, ...description } = publication(shape);
  return description;
}
export const bridgeSchema = ({ publications = {}, messagesIn = {}, messagesOut = {} }) => ({
  publications: Object.fromEntries(Object.entries(publications).map(([name, shape]) => [name, bridgePublication(shape)])),
  messagesIn,
  messagesOut,
});
export function assertContentExports(game, exports, development) {
  assert(game.assets || !exports.includes('pictures_facts'),
    `${game.name} exports pictures but its page has no assets directory; fix: set assets in page.mjs to the directory holding the asset manifest`);
  assert(game.assets || !exports.includes('content'),
    `${game.name} expects supplied content without any page assets; fix: use exact_game_web::export!(TheGame) for a page with no assets`);
  if (game.assets) {
    assert(exports.includes('content'), `${game.name} supplies asset facts but has no content export; fix: use exact_game_web::export!(TheGame, supplied)`);
    const missing = ['pictures_facts', 'shelve', 'record', 'absent', 'upload', 'arrived'].filter(name => !exports.includes(name));
    assert(!missing.length, `${game.name} lacks picture exports ${missing.join(', ')}; fix: add exact_game_web_pictures::export!(TheGame)`);
  }
  if (development && exports.includes('looks')) assert(game.looks, `${game.name} exports looks without a directory; fix: set looks in page.mjs to the directory holding the authored rows`);
  else if (development && game.looks) assert.fail(`${game.name} lacks the looks export; fix: add exact_game_web::export_looks!(Listed)`);
}
// The cache can hold records from older bakes. Only the baker knows which digests are current.
export async function currentAssets(cache) {
  const list = join(cache, 'runtime-files'), files = (await readFile(list, 'utf8')).split('\n');
  const required = ['catalogue', 'catalogue.paths', 'facts'];
  assert(required.every((name, i) => files[i] === name) && files.slice(required.length).every((name, i) =>
    name > files[required.length + i - 1] && /^(?:model-clips|records\/[0-9a-f]{16})$/.test(name)),
    `${list} is not a sorted list of runtime assets; fix: rebuild the asset cache`);
  return files;
}
export async function runtimeAssets(dist, at = 'assets') {
  const entries = await readdir(join(dist, at), { withFileTypes: true });
  return (await Promise.all(entries.map(e => { const path = at ? `${at}/${e.name}` : e.name; return e.isDirectory() ? runtimeAssets(dist, path) : path; }))).flat().sort();
}
export function sourceAttribution(entries, sources) {
  return Object.fromEntries(entries.map(({ file, modules }) => {
    const rows = modules.map(id => ({ file: id.replace(/^\.\//, ''), ...sizes(Buffer.from(sources[id])) })), rawTotal = rows.reduce((n, r) => n + r.raw, 0);
    return [file, rows.map(r => ({ ...r, share: Number((r.raw / rawTotal).toFixed(4)) }))];
  }));
}
export function pageReader(root, measure = sizes) {
  const seen = new Map();
  return async file => {
    const body = await readFile(resolve(root, file));
    if (seen.has(file)) assert(body.equals(seen.get(file).body), `${file} changed during byte accounting`);
    else seen.set(file, { body, sizes: measure(body) });
    return { file, ...seen.get(file).sizes };
  };
}
export async function verifyByteTable(root, table, read = pageReader(root)) {
  const files = await Promise.all(table.files.map(({ file }) => read(file)));
  assert.deepEqual(files, table.files, 'byte table files differ from disk');
  assert.deepEqual(summed(files), table.total, 'byte table total differs from the files on disk');
  if (table.assets) {
    const page = new Set(files.map(row => row.file));
    const names = (await runtimeAssets(root)).filter(name => !page.has(name));
    const assets = await Promise.all(names.map(async file => ({ file, raw: (await stat(join(root, file))).size })));
    assert.deepEqual(assets, table.assets.files, 'asset byte rows differ from the files on disk');
    assert.equal(assets.reduce((sum, row) => sum + row.raw, 0), table.assets.raw, 'asset byte total differs from disk');
  }
}
function functionsOf(counted) {
  const names = demangle(counted.functions.map(f => f.name)), kinds = {};
  counted.functions.forEach((f, i) => { const k = functionKind(names[i]); kinds[k] ??= { bytes: 0, functions: 0 }; kinds[k].bytes += f.bytes; kinds[k].functions++; });
  return { names, kinds };
}
export function assertStoreLinks(game, exports, names) {
  assert.equal(exports.includes('resume_live'), !!game.store, `resume_live export ${game.store ? 'missing from a store page' : 'linked by a page with no store'}`);
  if (!game.store) assert(!names.some(name => /^<?exact_game_web_store::/.test(name)), 'a page with no store links its module; fix: invoke its export only for a store page');
}
export function assertNoPublicationCode(names) {
  assert(!names.some(name => /exact_game_core::publish::|exact_game_web::bridge::/.test(name)), 'unused publication code in wasm; fix: link publications only from their exports');
}
export const deviceFeatures = names => ({
  pointerLock: names.includes('devices_lock'),
  wheel: names.includes('devices_wheel'),
  touch: names.includes('devices_virtual_motion'),
});
export function assertBridgeExports(exports) {
  assert(!exports.includes('bridge_new') || exports.includes('bridge_history'), 'the page exports bridge_new without bridge_history; fix: add bridge_history(s, reader) -> u64 = reader.history(s) to the custom calls! list, or use exact_game_web::export_bridge!()');
}
export function bridgeImports(shapes) {
  const fields = ['publications', 'messagesIn', 'messagesOut', 'bridgeWire', 'actions'];
  const names = new Bun.Transpiler({ loader: 'js' }).scan(shapes).exports;
  const missing = fields.filter(field => !names.includes(field));
  assert(!missing.length, `the page exports bridge_new but its schema is missing ${missing.join(', ')}; fix: in examples/schema.rs use exact_game_web::schema::Bridge::new(&ACTIONS).print::<TheGame>(SEED) with your action list or &[] for none`);
  return `import { encode, decode, encodedSize } from './wire.mjs'; import { ${fields.join(', ')} } from './schema.mjs';`;
}
export function assertNoDevelopmentLooks(bytes) {
  const exports = WebAssembly.Module.exports(new WebAssembly.Module(bytes)).map(e => e.name), { names } = functionsOf(inspectWasm(bytes));
  assert(!exports.includes('looks') && !names.some(n => /::look_rows::|lend_look_rows|install_look_(rows|part)/.test(n)), 'delivery holds development look installation; fix: bake constants and compile out the install path');
}
export function assertCompilerLinks(bytes, { game, kind, sidecar = {}, heard = false, mixer = false }) {
  const accounting = inspectWasm(bytes), { names, kinds } = functionsOf(accounting), links = ledger(bytes, accounting, names);
  assertKindCeilings(kinds, mixer ? {} : game.allowances?.[kind], bytes, links.functions);
  assertNoOrderedMap(links.functions);
  assertNothingDescriptive(names, bytes);
  assertNoDevelopmentLooks(bytes);
  if (!game.devices || mixer) assertNoDeviceRules(game.name, names);
  if (mixer) return;
  assertDeviceExports(game, WebAssembly.Module.exports(new WebAssembly.Module(bytes)).map(e => e.name));
  assertOneCallDriver(names, game.check?.singleView);
  if (!WebAssembly.Module.exports(new WebAssembly.Module(bytes)).some(e => e.name === 'bridge_new')) assertNoPublicationCode(names);
  if (!hasPost(sidecar)) assertNoPost(names, bytes);
  if (!heard && !WebAssembly.Module.exports(new WebAssembly.Module(bytes)).some(e => e.name === 'messages_attach')) assertNoDeliveryQueue(game.name, names);
  assertTierLinks(game, links.rows);
}
export function servedFile(root, pathname, path = { resolve, relative, isAbsolute, sep }) {
  const file = path.resolve(root, '.' + (pathname === '/' ? '/index.html' : pathname));
  const within = path.relative(root, file);
  return within && within !== '..' && !within.startsWith(`..${path.sep}`) && !path.isAbsolute(within) ? file : null;
}
export async function assertFreeSpace(destination, read = statfs, path = destination) {
  let disk;
  try { disk = await read(path); }
  catch (cause) {
    if (cause.code === 'ENOENT' && path !== dirname(path)) return assertFreeSpace(destination, read, dirname(path));
    throw Object.assign(Error(`disk capacity could not be read at ${path} for ${destination}. fix: check access to this volume and retry`, { cause }), { name: 'DiskCapacityError' });
  }
  const gib = Number(disk.bavail) * Number(disk.bsize) / 1024 ** 3;
  if (gib >= 15) return;
  const checked = await realpath(path).catch(() => path);
  const where = checked === destination ? destination : `${destination} (checked ${checked})`;
  throw Object.assign(Error(`disk capacity for ${where} is ${Math.floor(gib * 100) / 100} GiB free, below the 15 GiB minimum. fix: free space on this volume and retry`), { name: 'DiskCapacityError' });
}
export { pageHeaders };
export function serve(port, root, seen = () => {}) {
  return Bun.serve({ port, hostname: '127.0.0.1', async fetch(request) {
    const pathname = decodeURIComponent(new URL(request.url).pathname), answered = await seen(pathname);
    if (answered) return answered;
    const file = servedFile(root, pathname);
    if (!file) return new Response('Forbidden', { status: 403 });
    const body = Bun.file(file); if (!await body.exists()) return new Response('Not found', { status: 404 });
    return new Response(body, { headers: pageHeaders(body) });
  } });
}
/** Refuses protected output directories; all paths must already be canonical, and any .git entry counts. */
export function assertOutputDirectory(dist, tree, home, hasGit) {
  const within = relative(dist, tree);
  const containsTree = !within || (within !== '..' && !within.startsWith(`..${sep}`) && !isAbsolute(within));
  assert(!containsTree && dist !== home && dirname(dist) !== dist && !hasGit, `protected delivery directory ${dist}; fix: choose a dedicated page output directory outside these protected locations`);
}

// LLP 1183.011 B10 adds 12 retirement lines. B9 adds 7 for typed refusals and 14 for capacity signals.
export const runtimeCeilings = {
  host: 488 + 2 + 5 + 17 + 2 + 2 + 1 + 2 + 3 + 19 + 8 + 12 + 7 + 14,
  shipped: 402 + 175 + 45 + 236 + 21 + 35 + 3 + 86 + 215 + 1 + 6 + 1 + 28 + 27 + 14 + 9 + 7 + 3 + 6 + 2 + 49 + 24 + 2 + 68 + 20 + 30 + 17 + 3 + 6 + 72 + 2 + 256 + 19 + 12 + 4 + 73 + 8 + 1 + 12 + 7 + 14,
};
export const countsTowardRuntimeBudget = file =>
  !file.startsWith('examples/') && !/(^|\/)(dist(?:-kept)?|target|tests)\/|^check.mjs$|(^|\/)page\.mjs$/.test(file);

export async function build(argv = process.argv) {
  const game = await selectGame(argv), place = placeOf(game, RECORD);
  if (game.looks || game.assets) await assertFreeSpace(resolve(place.scratch));
  return withPageContent(game, place, () => buildPage(argv, game, place));
}

async function buildPage(argv, game, place) {
  let dist = resolve(process.env.GAME_WEB_DIST ?? game.dist);
  const written = new Set();
  const output = path => {
    const name = relative(dist, resolve(path));
    return name && name !== '..' && !name.startsWith(`..${sep}`) && !isAbsolute(name) ? name : null;
  };
  const writeFile = async (path, bytes) => { await writeDisk(path, bytes); const name = output(path); if (name) written.add(name); };
  const copyFile = async (from, to) => { await mkdir(dirname(to), { recursive: true }); await copyDisk(from, to); const name = output(to); if (name) written.add(name); };
  const development = argv.includes('--development'), seeded = argv.includes('--seed');
  const seed = seeded ? argv[argv.indexOf('--seed') + 1] : '';
  if (seeded) {
    const { pageSeeds, pageSeed } = await import('./tests/inject.mjs');
    assertSeed(seed, [...(await import('./tests/browser.mjs')).seeds, ...pageSeeds, ...(game.check?.seeds ?? [])]);
    game = pageSeed(game, seed);
  }
  const toolchain = development ? { name: 'stable', nightly: false, kind: null } : selectToolchain(argv, process.env);
  const target = resolve(place.target(toolchain.nightly ? `game/target/web-${toolchain.name}` : 'game/web/target', toolchain.nightly && toolchain.name));
  const { native, wasm: base } = toolchainEnv(toolchain, place.env ?? process.env);
  const { soundCfg } = await import('./tests/heard.mjs');
  const cfg = { 'one-session': 'web_seed_sessions', 'raise-unwritten': 'exact_render_seed_unwritten', 'cap-unwritten': 'exact_cap_seed_unwritten', 'hook-drops-payload': 'web_seed_drop_payload', 'delivery-linked': 'web_seed_linked', 'proof-exported': 'exact_architecture', 'post-picture': 'exact_post_seed', 'bloom-linked': 'exact_post_seed_bloom', 'digest-unchecked': 'web_seed_digest_unchecked', 'rebuild-gate-open': 'web_seed_rebuild_gate_open', 'unlit-post': 'plant_life_seed_unlit', 'crop-late': 'plant_life_seed_crop_late', 'glow-dropped': 'greybox_seed_glow_dropped' }[seed] ?? (soundCfg[seed] && `exact_sound_seed="${soundCfg[seed]}"`);
  const schemaEnv = cfg ? { ...native, CARGO_ENCODED_RUSTFLAGS: `--cfg=${cfg}`, CARGO_TARGET_DIR: resolve(place.scratch, 'web-seeded-native') } : native;
  const cargo = game.looks || game.assets ? native : schemaEnv;
  const { target_directory, build_directory = target_directory } = game.own ? { target_directory: cargo.CARGO_TARGET_DIR }
    : JSON.parse(await commandsFrom()(['cargo', 'metadata', '--locked', '--no-deps', '--format-version', '1', '--manifest-path', place.manifest], cargo));
  for (const path of new Set([target, dist, target_directory, build_directory])) await assertFreeSpace(path);
  if (schemaEnv !== cargo) await assertFreeSpace(schemaEnv.CARGO_TARGET_DIR);
  let rustLines = 0, shippedJsLines = 0, buildJsLines = 0;
  for await (const file of new Bun.Glob('**/*.{rs,mjs}').scan('game/web')) {
    if (!countsTowardRuntimeBudget(file)) continue;
    const lines = (await readFile(`game/web/${file}`, 'utf8')).trimEnd().split('\n').length;
    if (file.endsWith('.rs')) rustLines += lines;
    else if (file === 'build-ledger.mjs') assert(lines <= 90, 'ledger source ceiling: 90 lines');
    else if (file === 'pages.mjs') assert(lines <= 118 + 4 + 1 + 7, `page description reader ceiling with the Bun pin and the refusal of two pages of one name, 4 lines for a page played by its bindings and 7 for command validation: ${lines}/${118 + 4 + 1 + 7} lines`);
    else if (file === 'plain.mjs') { assert(lines <= 50, `plain conversion ceiling: ${lines}/50`); shippedJsLines += lines; }
    else if (file === 'head.mjs') assert(lines <= 100, `the head's reader ceiling: ${lines}/${100} lines`);
    else if (file === 'bun-pin.mjs' || file === 'bundler-pin.mjs') assert(lines <= 15, `a pin guard's ceiling: ${file} ${lines}/15 lines`);
    else if (file === 'development-scan.mjs') assert(lines <= 21, `artifact scan source ceiling: ${lines}/21`);
    else if (file === 'build.mjs') buildJsLines += lines;
    else shippedJsLines += lines;
  }
  const count = async file => (await readFile(`game/web/${file}`, 'utf8')).trimEnd().split('\n').length;
  // README.md lists the contributions to the host, worker and build limits.
  assert(await count('embed.mjs') <= 150 && await count('host.mjs') + await count('worker.mjs') <= runtimeCeilings.host, 'embedding source ceiling');
  const publicationRust = await Promise.all(['core/src/publish.rs', 'session/src/publications.rs', 'web/src/bridge.rs'].map(async path => (await readFile(`game/${path}`, 'utf8')).split(/\n#\[cfg\((?:test|all\(test, debug_assertions\))\)\]\nmod /)[0].split('\n').length));
  assert(publicationRust.reduce((a, b) => a + b, 0) <= 711, 'publication production Rust ceiling: 590 + 90 lines, and 31 for names in a sorted list so a page links no hash table');
  const ceilings = [946 + 685 + 120 + 120 + 14 + 118 + 13 + 76 + 20 + 122 + 272 + 9 + 31 + 10 + 30 + 37 + 13 + 17 + 3 - 5 + 15, runtimeCeilings.shipped, 511 + 9 + 5 + 4 + 5 + 6 + 45 + 1 + 1 + 8 - 1 + 1 + 6 + 6 + 2 + 6 + 40 + 1 + 10 + 4 + 16 + 3 + 1 + 6 + 14 + 3 + 2 + 1 + 3 + 1 + 1 + 1 + 3 + 1 + 3 + 2 + 2 + 1 + 2 + 39 + 28 + 7 + 7 + 2 + 1 + 6 + 5 + 3 + 14 + 5 + 10 + 10 + 2 + 3 + 2 + 5 - 36 + 4 + 6];
  assert(rustLines <= ceilings[0] && shippedJsLines <= ceilings[1] && buildJsLines <= ceilings[2], `source ceiling: Rust ${rustLines}/${ceilings[0]}, shipped JS ${shippedJsLines}/${ceilings[1]}, build.mjs ${buildJsLines}/${ceilings[2]}`);
  assertToolchainsAgree(await readFile('loop/tables/units/engine-game-miri.toml', 'utf8'), await readFile('tools/browser/cargo-check.mjs', 'utf8'));
  const markers = [...deliveryRefusalMarkers, ...storeRefusalMarkers(await readFile('game/store/src/refusal.rs', 'utf8')), ...(game.refusals?.marker ? [[`${game.name} refusal`, game.refusals.marker]] : [])];
  if (!development) await resolveOptimizer(); // Before anything is compiled: a delivery with no pinned optimizer is refused here.
  if (game.own) game = { ...game, dir: dirname(place.manifest) };
  const cwd = game.own ? game.dir : undefined, run = commandsFrom(cwd);
  const stable = await run(['rustc', '--version'], native);
  assert(!stable.includes('nightly'), `native commands run on ${stable}; fix: pin a stable compiler in rust-toolchain.toml`);
  const probe = Bun.spawnSync(['rustc', '--version'], { cwd, env: base, stderr: 'pipe' });
  assert(probe.exitCode === 0, `toolchain ${toolchain.name} is not installed; fix: rustup toolchain install ${toolchain.name} --profile minimal --component rust-src --component llvm-tools`);
  toolchain.version = probe.stdout.toString().trim();
  await mkdir(dist, { recursive: true });
  dist = await realpath(dist);
  const git = await lstat(join(dist, '.git')).catch(error => { if (error.code !== 'ENOENT') throw error; });
  const tree = await realpath('.'); assertOutputDirectory(dist, tree, await realpath(homedir()), !!git);
  const claim = join(dist, 'bytes.json'), entries = (await readdir(dist)).sort();
  const info = await lstat(claim).catch(error => { if (error.code !== 'ENOENT') throw error; });
  const mark = info?.isFile() && await readFile(claim, 'utf8').then(JSON.parse).catch(error => { if (!(error instanceof SyntaxError)) throw error; });
  const compressor = `Bun ${Bun.version} gzipSync and brotliCompressSync defaults`;
  const pending = entries.length === 1 && entries[0] === 'bytes.json.next' && (await lstat(claim + '.next')).isFile();
  assert(!entries.length || pending || ((mark?.directory === Bun.hash(dist).toString(16) || (mark && !('directory' in mark) && dist.startsWith(tree + sep))) && Array.isArray(mark?.files) && /^Bun [\d.]+ gzipSync and brotliCompressSync defaults$/.test(mark?.compressor)), `unclaimed delivery directory ${dist} contains ${entries.slice(0, 20).map(name => JSON.stringify(name)).join(', ')}${entries.length > 20 ? ` and ${entries.length - 20} more` : ''}; fix: choose an empty GAME_WEB_DIST or move these entries out`);
  for (const name of entries.filter(name => name !== 'bytes.json')) await rm(join(dist, name), { recursive: true, force: true });
  await rm(claim, { force: true });
  await writeDisk(claim + '.next', JSON.stringify({ directory: Bun.hash(dist).toString(16), files: [], compressor }) + '\n');
  await rename(claim + '.next', claim);
  written.add('bytes.json');
  const sysroot = await run(['rustc', '--print', 'sysroot'], base);
  if (toolchain.nightly) for (const [path, component] of [['lib/rustlib/src/rust/library/Cargo.lock', 'rust-src'], ...(process.platform === 'darwin' ? [[`lib/rustlib/${process.arch === 'arm64' ? 'aarch64' : 'x86_64'}-apple-darwin/lib/libLLVM.dylib`, 'llvm-tools']] : [])]) {
    assert(await Bun.file(`${sysroot}/${path}`).exists(), `${toolchain.name} lacks ${component}; fix: rustup component add ${component} --toolchain ${toolchain.name}`);
  }
  const flags = [...sourcePathFlags(sysroot), ...place.remap, ...(toolchain.nightly ? NIGHTLY_RUSTC : [])];
  const env = { ...base, CARGO_ENCODED_RUSTFLAGS: flags.join('\x1f'), CARGO_TARGET_DIR: target, CARGO_PROFILE_RELEASE_STRIP: 'debuginfo', CARGO_PROFILE_RELEASE_OPT_LEVEL: 'z' };
  if (cfg) env.CARGO_ENCODED_RUSTFLAGS += `\x1f--cfg=${cfg}`;
  const speed = (process.env.EXACT_GAME_WEB_SPEED ?? '').split(',').filter(Boolean).map(p => p.split(':'));
  assert(speed.every(([p, level = '3']) => ['render-core', 'store', 'core'].includes(p) && ['1', '2', '3', 's', 'z'].includes(level)), 'unknown speed package or level');
  const optimizations = development ? [] : speed.flatMap(([p, level = '3']) => ['--config', `profile.release.package.exact-game-${p}.opt-level=${isNaN(Number(level)) ? JSON.stringify(level) : level}`]);
  const assetFiles = [];
  const content = (game.looks || game.assets) && await checkContent(game, place, target, native, development ? dist : null);
  if (content) {
    Object.assign(env, content.looks);
    if (development && game.looks) written.add('looks');
    if (game.assets) for (const name of await currentAssets(content.cache)) {
      const file = `assets/${name}`;
      await copyFile(join(content.cache, name), join(dist, file));
      assetFiles.push({ file, raw: (await stat(join(dist, file))).size });
    }
  }
  const schema = seedHeld(await run(['cargo', 'run', '--locked', '--manifest-path', place.manifest, '-p', game.package, '--example', 'schema', '--quiet'], schemaEnv), game);
  const commandLine = schema.match(/^export const developmentCommands = (.+);$/m);
  assert(commandLine, 'the schema must print `export const developmentCommands = [...];` (use exact_game_web::schema::print)');
  const commandMarkers = JSON.parse(commandLine[1]);
  const [shapes, namesLine] = schema.replace(commandLine[0] + '\n', '').split('\nexport const names = ');
  const sidecar = JSON.parse(namesLine.replace(/;$/, ''));
  const wasmBuild = (example, { manifest, pkg } = { manifest: place.manifest, pkg: game.package }) => pageWasm(['build', '--manifest-path', manifest, '-p', pkg, ...(example ? ['--example', example] : ['--lib']), ...optimizations, '--target', 'wasm32-unknown-unknown', ...(development ? [] : ['--release']), '--locked', ...(toolchain.nightly ? NIGHTLY_CARGO : [])], pkg, example, { ...env, EXACT_GAME_WEB_POST: development || hasPost(sidecar) ? '1' : '0' }, !development, cwd);
  const sourcePath = await ownCopy(await wasmBuild(game.entry));
  const profile = development ? 'debug' : 'release';
  const compiler = await readFile(sourcePath), compilerModule = await WebAssembly.compile(compiler);
  const schemaValues = (game.embed || game.away)
    && await import(`data:text/javascript;base64,${Buffer.from(shapes).toString('base64')}`);
  if (game.away) assert(schemaValues.messagesIn?.[game.away.topic] === 'U64', 'away topic must take U64 milliseconds; fix: export its message shape');
  await writeFile(`${dist}/names.json`, JSON.stringify(sidecar));
  const exports = WebAssembly.Module.exports(compilerModule).map(e => e.name);
  Object.assign(game, deviceFeatures(exports));
  assertBridgeExports(exports);
  assertContentExports(game, exports, development);
  if (!development) assertNoCheckOnly(exports, ''); // Where the exports are first read: a proof's build taken for a delivery is named as one, before any other scan refuses what else it holds.
  const wasmNames = functionsOf(inspectWasm(compiler)).names;
  assertStoreLinks(game, exports, wasmNames);
  const heard = assertHeard(game.name, sidecar, exports), bridge = exports.includes('bridge_new');
  const embed = game.embed && embedSource(await readFile('game/web/embed.mjs', 'utf8'), game.embed.command, schemaValues.messagesIn, bridge, development || game.frameRate);
  if (development) {
    assertOneCallDriver(wasmNames, game.check?.singleView);
    if (!heard && !exports.includes('messages_attach')) assertNoDeliveryQueue(game.name, wasmNames);
  }
  const named = await optimizeWasm(sourcePath, development, { check: bytes => assertCompilerLinks(bytes, { game, kind: toolchain.kind, sidecar, heard }) });
  if (development) await rm(`${target}/${game.name}-${toolchain.name}-release.named.wasm`, { force: true }); else await writeFile(`${target}/${game.name}-${toolchain.name}-release.named.wasm`, named);
  const stripped = stripNames(named), module = await WebAssembly.compile(stripped);
  const seedName = argv.includes('--seed-name') ? argv[argv.indexOf('--seed-name') + 1] : '';
  if (argv.includes('--seed-name')) assert(seedName, '--seed-name requires a sidecar name');
  const wasm = seedName ? Buffer.concat([stripped, Buffer.from(seedName)]) : stripped;
  if (!development) assertNoRefusalSentences(wasm, markers);
  await writeFile(`${dist}/fixture.wasm`, wasm);
  const wasmImports = WebAssembly.Module.imports(module);
  if (game.osText) assert(wasmImports.every(i => i.module === 'exact_os_text' && ['shape_line', 'rasterize_glyph'].includes(i.name) && i.kind === 'function'), `osText wasm imports only exact_os_text::{shape_line, rasterize_glyph}, got ${JSON.stringify(wasmImports)}`);
  else assert.deepEqual(wasmImports, [], 'wasm has no imports');
  if (!development) assertNoNames(wasm, sidecar, game.namesHeld?.[toolchain.kind] ?? [], toolchain.name);
  const frameRate = development || game.frameRate;
  const messages = protocolOf(JSON.parse(await readFile('game/web/messages.json', 'utf8')), [...(heard ? ['sound'] : []), ...(bridge ? ['bridge'] : []), ...(game.away ? ['away'] : []), ...(game.devices ? ['devices'] : []), ...(game.pointerLock || game.wheel ? ['pointerLock'] : []), ...(development && game.looks ? ['looks'] : []), ...(development ? ['development'] : []), ...(frameRate ? ['frames'] : [])]);
  const protocol = rows => `// Generated from messages.json.\nexport const messages = ${JSON.stringify(rows)};\n`;
  const tables = await Promise.all(refusalSources(game).map(async ([path, n]) => refusalTable(await readFile(path, 'utf8'), n)));
  const refusals = Object.assign({}, ...tables);
  assert.equal(Object.keys(refusals).length, tables.reduce((n, t) => n + Object.keys(t).length, 0), 'refusal codes are unique across crates');
  if (heard) refusals.names = JSON.parse(await run(['cargo', 'run', '--locked', '--manifest-path', place.manifest, '-p', game.package, '--example', 'sounds', '--quiet'], schemaEnv));
  await writeFile(`${dist}/refusals.json`, JSON.stringify(refusals));
  const baseSources = { './schema.mjs': shapes + (game.embed && !bridge ? '\nexport const publications = {};\n' : '\n'),
    './protocol.mjs': protocol(messages) };
  for (const name of ['host', 'worker', 'refusal', 'wire', 'record']) baseSources[`./${name}.mjs`] = await readFile(`game/web/${name}.mjs`, 'utf8');
  for (const name of ['ring', 'command-reader', 'reply-schema']) baseSources[`./ring/${name}.mjs`] = await readFile(`gpu/ring/${name}.mjs`, 'utf8');
  baseSources['./ring/shared/replies.mjs'] = await readFile('gpu/web/shared/replies.mjs', 'utf8');
  const omitted = Object.entries(schemaValues?.publications ?? {}).filter(([, shape]) => publication(shape).plain === null).map(([name]) => name);
  baseSources['./worker.mjs'] = baseSources['./worker.mjs'].replace('OMITTED_PUBLICATIONS', JSON.stringify(omitted));
  if (frameRate) baseSources['./frames.mjs'] = marked(await readFile('game/dev/frames.mjs', 'utf8'), development);
  if (game.embed) baseSources['./embed.mjs'] = embed;
  for (const [name, enabled] of Object.entries({ plain: game.embed, store: game.store, assets: game.assets, 'os-text': game.osText })) if (enabled) baseSources[`./${name}.mjs`] = await readFile(`game/web/${name}.mjs`, 'utf8');
  // These entry points are kept out of line so the compiler's links name frames that can carry mips.
  const mips = development || frameMipCommands(wasmNames);
  const compute = development || !!game.compute || frameComputeCommands(wasmNames);
  const timestamps = resolveTimestamps(game, development, argv);
  baseSources['./ring/command-reader.mjs'] = baseSources['./ring/command-reader.mjs'].replaceAll('EXACT_GPU_MIPS', String(mips)).replaceAll('EXACT_GPU_COMPUTE', String(compute));
  const { soundSeed } = await import('./tests/inject.mjs'), soundFiles = ['sound.mjs', 'sound-worker.mjs', 'worklet.mjs'], gated = heard || seed === 'sound-eager';
  if (gated) for (const name of soundFiles) baseSources[`./${name}`] = soundSeed(name, await readFile(`game/web/${name}`, 'utf8'), seed);
  const html = startEarly(await readFile(game.html ? join(game.dir, game.html) : 'game/web/index.html', 'utf8'));
  const checkModule = game.check?.module && `./${basename(game.check.module)}`;
  if (checkModule) baseSources[checkModule] = await readFile(join(game.dir, game.check.module), 'utf8');
  baseSources['./host.mjs'] = baseSources['./host.mjs'].replace('/* BRIDGE_IMPORTS */', bridge ? bridgeImports(shapes) : '');
  if (bridge) {
    baseSources['./worker-wire.mjs'] = wireMode(baseSources['./wire.mjs'], false);
    baseSources['./bridge-read.mjs'] = wireMode(baseSources['./wire.mjs'], true);
    baseSources['./worker.mjs'] = baseSources['./worker.mjs'].replace("from './wire.mjs'", "from './worker-wire.mjs'");
  }
  baseSources['./worker.mjs'] = baseSources['./worker.mjs'].replace('/* BRIDGE_IMPORTS */', bridge ? "import { decode } from './bridge-read.mjs'; import { messagesIn } from './schema.mjs';" : '');
  if (frameRate) baseSources['./worker.mjs'] = "import { frameMeter } from './frames.mjs';\n" + baseSources['./worker.mjs'];
  if (development) {
    baseSources['./host.mjs'] = baseSources['./host.mjs'].replace('    firstFrame:', "    development: (topic, bytes) => request('development', { topic, bytes: [...bytes] }),\n    firstFrame:");
    baseSources['./worker.mjs'] = baseSources['./worker.mjs'].replace("  if (LOOKS && data.type === 'looks')", `  if (data.type === 'development') {
    if (data.bytes.length > 65536) throw Error('command exceeds 64 KiB; fix: reduce its payload');
    const at = wasm.next_tick(pointer);
    put(encode({ at, player: 0, kind: { name: 'Message', 0: { topic: data.topic, payload: data.bytes } } }, input));
    invoke('input'); schedule(); return { ok: true, tick: String(at) };
  }
  if (LOOKS && data.type === 'looks')`);
  }
  for (const id of ['./host.mjs', './worker.mjs', './wire.mjs']) baseSources[id] = baseSources[id].replace('function encode(value, shape, bytes)', bridge ? 'function encode(value, shape, bytes)' : 'function encode(value, shape)');
  baseSources['./wire.mjs'] = `const BRIDGE = ${bridge};\n${baseSources['./wire.mjs']}`;
  if (seed) { const { ringSeed } = await import('./tests/inject.mjs'); baseSources['./ring/ring.mjs'] = ringSeed(baseSources['./ring/ring.mjs'], seed); }
  const ring = baseSources['./ring/ring.mjs'];
  baseSources['./ring/ring.mjs'] = (development ? ring : stripRingFixture(ring)).replaceAll('EXACT_GPU_TIMESTAMPS', String(timestamps));
  const bare = gateSeams(baseSources, { ...game, frameRate, looks: development && game.looks }, gated, !!game.assets, bridge, exports.includes('pipeline_hints'));
  const files = ['fixture.wasm', 'index.html', ...(development && game.looks ? ['looks'] : [])];
  for (const name of game.files ?? []) {
    assert(typeof name === 'string' && output(join(dist, name)) === name, `${name} is not a relative asset path; fix: list a file inside the page directory`);
    assert(!files.includes(name) && !written.has(name), `${name} replaces a build output; fix: choose another asset path`);
    await copyFile(join(game.dir, name), join(dist, name)); files.push(name);
  }
  if (game.embed) { await writeFile(`${dist}/embed.html`, await readFile(join(game.dir, game.embed.html), 'utf8')); files.push('embed.html'); }
  let prodSources = baseSources, prodHtml = html, sourceModules;
  if (development) {
    if (seed.startsWith('publish-') || seed.startsWith('embed-') || seed.startsWith('away-') || seed.startsWith('page-')) (await import('./tests/inject.mjs')).deliverySeed(baseSources, seed);
    await mkdir(`${dist}/ring/shared`, { recursive: true });
    await writeFile(`${dist}/index.html`, html);
    for (const [id, code] of Object.entries(baseSources)) { const rel = id.slice(2); await writeFile(`${dist}/${rel}`, marked(code)); files.push(rel); }
    assertUnbundledDev(files, ['schema.mjs', 'frames.mjs', 'protocol.mjs', 'host.mjs', 'worker.mjs', 'refusal.mjs', 'wire.mjs', 'record.mjs', 'ring/ring.mjs', 'ring/command-reader.mjs', 'ring/reply-schema.mjs', 'ring/shared/replies.mjs', ...(bridge ? ['worker-wire.mjs', 'bridge-read.mjs'] : []), ...(game.embed ? ['embed.mjs', 'plain.mjs'] : []), ...(game.store ? ['store.mjs'] : []), ...(heard ? soundFiles : []), ...(game.assets ? ['assets.mjs'] : []), ...(game.osText ? ['os-text.mjs'] : [])]);
  } else {
    const hostExports = ['open'];
    prodSources = { ...baseSources };
    const unpreserved = seed && (await import('./tests/inject.mjs')).deliverySeed(prodSources, seed);
    if (checkModule) {
      const names = game.check.exports.join(', ');
      prodSources['./host.mjs'] = `${baseSources['./host.mjs']}\nexport { ${names} } from '${checkModule}';\n`;
      prodHtml = html.replace(`import { open } from './host.mjs';\nimport { ${names} } from '${checkModule}';`, `import { open, ${names} } from './host.mjs';`);
      assert(prodHtml !== html, `${game.html} does not import { ${names} } from '${checkModule}' on the line after open's; fix: import them so, and the delivery imports both from its host`);
      hostExports.push(...game.check.exports);
    }
    const minify = !argv.includes('--seed-unminified');
    const scripts = await bundleScripts(prodSources, { embed: game.embed, heard, minify });
    const [hostB, workerB] = scripts;
    await writeFile(`${dist}/index.html`, prodHtml);
    for (const bundle of scripts) { const emitted = bundle.chunks.map(c => c.file); for (const c of bundle.chunks) { assertMinifiedJs(c.file, c.code, emitted); if (files.includes(c.file)) assert.equal(await readFile(`${dist}/${c.file}`, 'utf8'), c.code, `${c.file} differs between entry bundles`); else { await writeFile(`${dist}/${c.file}`, c.code); files.push(c.file); } } }
    assertWorkerWasmUrl(workerB.main.code, false);
    if (!unpreserved) assertDeliveryPreserved(hostB.chunks.map(c => c.code).join('\n'), workerB.chunks.map(c => c.code).join('\n'), messages, hostExports, ['bindEncoder', 'encodeWire', 'decodeReplies', 'decodeReport', 'encode', 'input', 'argumentsShape', 'seed'], { devices: game.devices, bridge });
    for (const [kind, absent, optional] of [['sound', !heard, soundFiles], ['assets', !game.assets, ['assets.mjs']], ['embed', !game.embed, ['embed.mjs', 'plain.mjs']], ['osText', !game.osText, ['os-text.mjs']], ['timestamps', !timestamps, []], ['compute', !compute, []]]) if (absent && !unpreserved) for (const [entry, shipped] of [[game.embed ? ['./host.mjs', './embed.mjs'] : './host.mjs', hostB], ['./worker.mjs', workerB]]) {
      const sources = { ...prodSources }; for (const [name, [gatedText, bareText]] of Object.entries(bare[kind])) { assert(sources[name].includes(gatedText)); sources[name] = sources[name].replace(gatedText, () => bareText); }
      for (const name of optional) delete sources[`./${name}`];
      const without = await bundleJs(entry, sources, { minify }), files = b => b.chunks.map(c => [c.file, c.code]);
      assert(JSON.stringify(files(shipped)) === JSON.stringify(files(without)), `${game.name}'s ${entry.slice(2)} is not what it bundles to with its ${kind} glue deleted and its modules absent; fix: keep authored text outside engine capability gates`);
    }
    const chunks = scripts.flatMap(b => b.chunks);
    sourceModules = sourceAttribution(chunks, prodSources);
    if (!game.store) assert(!Object.values(sourceModules).flat().some(row => row.file === 'store.mjs'), 'a page without store includes its module; fix: keep the store source out of its bundle graph');
    assertNoCheckOnly(WebAssembly.Module.exports(module).map(e => e.name), chunks.map(c => c.code).join('\n'));
  }
  let mixer;
  if (heard) {
    const plain = argv.includes('--seed-plain-mixer') || !functionsOf(inspectWasm(compiler)).names.some(name => HEARD_SET.test(name));
    const mixerPath = await wasmBuild(plain ? 'mixer_plain' : 'mixer', place.mixer);
    const mixerNamed = await optimizeWasm(mixerPath, development, { check: bytes => assertCompilerLinks(bytes, { game, kind: toolchain.kind, mixer: true }) }), mixerWasm = stripNames(mixerNamed);
    assert(!plain || !functionsOf(inspectWasm(mixerNamed)).names.some(name => HEARD_SET.test(name) || /^(<exact_game_audio::(voice::Poles|sound::Distance)>::|exact_game_audio::(sound::(falloff|read_heard)|voice::render)\b)/.test(name)), 'mixer_plain.wasm links a filter or a distance model; fix: reach them only from Mixer::new and Audio::decode');
    assert.deepEqual(WebAssembly.Module.imports(await WebAssembly.compile(mixerWasm)), [], 'mixer.wasm has no imports');
    if (!development) assertNoRefusalSentences(mixerWasm);
    await writeFile(`${dist}/mixer.wasm`, mixerWasm); files.push('mixer.wasm');
    const counted = inspectWasm(mixerNamed), { names: demangled, kinds: mixerKinds } = functionsOf(counted);
    const functions = counted.functions.map((f, i) => ({ name: demangled[i], bytes: f.bytes }));
    if (!development) assertKindCeilings(mixerKinds, {}, mixerWasm, functions);
    mixer = { module: plain ? 'mixer_plain' : 'mixer', functionBodies: mixerKinds, functions: functions.sort((a, b) => b.bytes - a.bytes).slice(0, 20) };
  }
  if (argv.includes('--seed-home-path')) await writeFile(`${dist}/fixture.wasm`, Buffer.concat([wasm, Buffer.from(homedir())]));
  if (game.embed) {
    const manifest = { files: [...files, 'names.json', 'refusals.json', 'bridge.json', ...(game.assets ? await runtimeAssets(dist) : [])], recordBytes: 262144, packetBytes: 65536, ...bridgeSchema(schemaValues), command: game.embed.command };
    await writeFile(`${dist}/bridge.json`, JSON.stringify(manifest) + '\n'); files.push('bridge.json');
  }
  for (const name of [...files, 'refusals.json']) assert(!(await readFile(`${dist}/${name}`)).includes(Buffer.from(homedir())), `home path in ${name}; fix: remap compiler paths`);
  const onRefusal = { file: 'refusals.json', ...sizes(await readFile(`${dist}/refusals.json`)) };
  const read = pageReader(dist);
  const bytes = await Promise.all(files.map(read)), total = summed(bytes);
  const accounting = inspectWasm(named), { names, kinds } = functionsOf(accounting);
  const wasmLedger = ledger(named, accounting, names);
  if (!development) assertKindCeilings(kinds, game.allowances?.[toolchain.kind], wasm, wasmLedger.functions);
  const recordKind = recordKindFor(game, toolchain.kind);
  const ledgerKind = !game.own && toolchain.kind && (game.record?.[toolchain.kind] ?? `${game.name}-${toolchain.kind}`);
  const recordCommand = place.command ?? `bun game/web/build.mjs --game ${game.own ? JSON.stringify(game.dir) : game.name}${argv.includes('--store') ? ' --check --store' : ''}${toolchain.name === NIGHTLY ? '' : ` --toolchain ${toolchain.name}`} --record`;
  const recording = argv.includes('--record') && recordKind && !seed;
  const records = place.records();
  const at = argv.indexOf('--record-allowance'), tierAllowance = at < 0 ? undefined : { bytes: Number(argv[at + 1]), for: argv[at + 2] };
  assert(!tierAllowance || allowanceValid(tierAllowance), '--record-allowance needs whole kibibytes and a reason; fix: pass --record-allowance <a multiple of 1024> "what exceeds the tier"');
  const ledgers = JSON.parse(await readFile('game/web/bytes-ledger-recorded.json', 'utf8'));
  const ledgerDelta = compareLedger(wasmLedger, recording && ledgerKind ? wasmLedger : ledgers[ledgerKind], ledgerKind, recordCommand);
  await writeFile(`${dist}/ledger.json`, JSON.stringify({ ...wasmLedger, delta: ledgerDelta }, null, 2) + '\n');
  const byteTable = { directory: Bun.hash(dist).toString(16), game: game.name, profile, toolchain: { name: toolchain.name, version: toolchain.version }, optimizer: development ? null : OPTIMIZER_VERSION, seed: seed || null, files: bytes, total, onRefusal, ...(sourceModules ? { sourceModules } : {}), ...(mixer ? { mixer } : {}), ceiling: game.ceiling, within: total.brotli <= game.ceiling, shaders: game.shaders, ledger: { file: 'ledger.json', total: wasmLedger.total, rows: wasmLedger.rows, delta: ledgerDelta }, functionBodies: kinds, codeBytes: accounting.codeBodies, dataBytes: accounting.dataBytes, compressor };
  if (assetFiles.length) byteTable.assets = { files: assetFiles, raw: assetFiles.reduce((sum, row) => sum + row.raw, 0) };
  await verifyByteTable(dist, byteTable, read);
  await writeDisk(claim + '.next', JSON.stringify(byteTable, null, 2) + '\n');
  await rename(claim + '.next', claim);
  const limit = tierLimit(game.ceiling, { tierAllowance });
  if (recording && !records[recordKind] && total.brotli > limit)
    throw Error(`the first ${recordKind} record is ${total.brotli} Brotli bytes, above the limit of ${limit} (ceiling ${game.ceiling}, allowance ${tierAllowance?.bytes ?? 0}, path slack ${SLACK}). See ${claim} for files and ${dist}/ledger.json for raw Wasm sizes. fix: remove ${total.brotli - limit} Brotli bytes${game.own ? '' : `, or pass --record-allowance ${Math.ceil((total.brotli - game.ceiling - SLACK) / 1024) * 1024} "what exceeds the tier"`}`);
  if (argv.includes('--check') && game.check?.example) {
    const { example, wasm: probe, instrument: instrumented } = game.check, { instrument, probing, pictureCheck, soundCheck } = await import('./tests/inject.mjs');
    await mkdir(`${dist}/check`, { recursive: true });
    const probePath = await wasmBuild(example);
    const probes = stripNames(await optimizeWasm(probePath, development));
    const probeExports = WebAssembly.Module.exports(await WebAssembly.compile(probes)).map(e => e.name);
    assertContentExports({ ...game, name: `${game.name} check example ${example}` }, probeExports, development);
    if (!development) assertNoRefusalSentences(probes, markers);
    await writeFile(`${dist}/check/${probe}`, probes);
    const test = instrumented ? instrument(baseSources['./host.mjs'], baseSources['./worker.mjs'], seed, html) : probing(prodSources['./host.mjs'], baseSources['./worker.mjs'], prodHtml, checkModule);
    const checkProtocol = protocol({ ...messages, ...test.messages });
    const shared = ['schema.mjs', 'refusal.mjs', 'wire.mjs', 'record.mjs', ...(frameRate ? ['frames.mjs'] : []), ...(bridge ? ['worker-wire.mjs', 'bridge-read.mjs'] : []), ...(game.store ? ['store.mjs'] : []), ...(checkModule ? [checkModule.slice(2)] : [])];
    const checkSources = { ...prodSources, './check/host.mjs': test.host, './check/worker.mjs': test.worker, './check/protocol.mjs': checkProtocol, ...Object.fromEntries([...shared.map(name => [name, baseSources[`./${name}`]]), ...Object.entries(gated ? soundCheck(prodSources) : {}), ...(game.assets ? [['assets.mjs', pictureCheck(prodSources['./assets.mjs'])]] : [])].map(([name, code]) => [`./check/${name}`, code])) };
    await writeFile(`${dist}/check/index.html`, test.html); await copyFile(`${dist}/refusals.json`, `${dist}/check/refusals.json`); await copyFile(`${dist}/names.json`, `${dist}/check/names.json`);
    if (development) for (const [id, code] of Object.entries(checkSources).filter(([id]) => id.startsWith('./check/'))) await writeFile(`${dist}/${id.slice(2)}`, marked(code));
    else for (const entry of ['./check/host.mjs', './check/worker.mjs']) { const b = await bundleJs(entry, checkSources, { marks: true }), emitted = b.chunks.map(c => c.file); for (const c of b.chunks) { assertMinifiedJs(c.file, c.code, emitted); await writeFile(`${dist}/check/${c.file}`, c.code); } if (entry.endsWith('worker.mjs')) assertWorkerWasmUrl(b.main.code, true); }
  }
  if (!development) await checkOutput(dist, written, commandMarkers);
  const webgpu = argv.includes('--webgpu') ? await (await import('./tests/held.mjs')).checkDelivery(serve, dist, toolchain.kind, argv[argv.indexOf('--webgpu') + 1]) : undefined;
  if (recording && !records[recordKind]) await writeFile(place.record, place.appended(recordKind, { total: total.brotli, grow: [], ...(tierAllowance ? { tierAllowance } : {}) }));
  const recorded = recordKind && recordedRow(place.records(), recordKind, recordCommand, place.record);
  if (argv.includes('--check') && recorded && !seed) assertRecorded(total.brotli, recorded, recordKind, game.ceiling, 0, place.record);
  if (recording && ledgerKind) { const { functions: _f, ...reference } = wasmLedger; ledgers[ledgerKind] = reference; await writeFile('game/web/bytes-ledger-recorded.json', JSON.stringify(ledgers, null, 2) + '\n'); }
  const result = { build: 'plain exports', game: game.name, profile, toolchain: `${toolchain.name} (${toolchain.version})`, seed: seed || null, bytes: total, ceiling: game.ceiling, recorded: recorded ? recorded.total + recorded.grow.reduce((n, g) => n + g.bytes, 0) : null, source: { rustLines, jsLines: shippedJsLines + buildJsLines, shippedJsLines, buildJsLines }, webgpu };
  if (argv.includes('--bytes')) Object.assign(result, byteTable);
  console.log(JSON.stringify(result));
  return { game, dist, description: content?.description };
}

if (import.meta.main) {
  if (process.argv.some(arg => arg === '--help' || arg === '-h')) console.log(`usage: bun game/web/build.mjs --game <${Object.keys(games).join(' | ')} | the directory of a page.mjs> [--development] [--toolchain stable|nightly-YYYY-MM-DD|nightly] [--check [--store]] [--webgpu hardware|software] [--bytes] [--record [--record-allowance bytes "reason"]] [--serve]\nRelease builds default to --toolchain ${NIGHTLY} unless EXACT_GAME_WEB_TOOLCHAIN is set.\n--toolchain nightly selects Rust's rolling nightly.`);
  else {
    const { game, dist } = await build();
    if (process.argv.includes('--serve')) console.log(`${game.title}: http://127.0.0.1:${serve(8000, dist).port}`);
  }
}
