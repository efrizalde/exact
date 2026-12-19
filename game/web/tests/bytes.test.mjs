import { demangle } from '../build-ledger.mjs';
import { qualityRecord } from '../../starter/3d/page.mjs';
import { assertOneCallDriver } from './devices.mjs';
import { descriptionGuard, importsAt, missingRowGuard, recordGuard, subscriberGuard, textAssetGuard } from './build-guards.mjs';
import assert from 'node:assert/strict';
import { copyFile, mkdir, mkdtemp, readFile, rm, symlink, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve, win32 } from 'node:path';
import { brotliCompressSync, gzipSync } from 'node:zlib';
import { describe, test } from 'bun:test';
import { checkColumns } from '../fixture/tests/probes/columns.mjs';
import { assertNoPost } from '../../post/tests/linked.mjs';
import {
  splitFixtureDirect,
  splitFixtureShared,
  assertMessagesCovered,
  assertDeliveryReportComplete,
} from './messages.mjs';
import {
  refusalSources,
  refusalCheckSources,
  refusalTable,
  assertCompilerLinks,
  assertKindCeilings,
  assertNoRefusalSentences,
  deliveryRefusalMarkers,
  storeRefusalMarkers,
  functionKind,
  pageReader,
  withoutEmbed,
  withoutTimestamps,
  withoutCompute,
  verifyByteTable,
  selectToolchain,
  assertToolchainsAgree,
  assertRecorded,
  recordedRow,
  tierLimit,
  SLACK,
  recordKindFor,
  toolchainEnv,
  assertSeed,
  NIGHTLY,
  CEILING,
  TIERS,
  selectGame,
  assertNoNames,
  bundleJs,
  stripRingFixture,
  assertWorkerWasmUrl,
  assertMinifiedJs,
  assertUnbundledDev,
  assertDeliveryPreserved,
  sourceAttribution,
  soundGate,
  withoutSound,
  protocolOf,
  AUDIO_LIST,
  assertNoCheckOnly,
  startEarly,
  marked,
  assertHeard,
  assertFreeSpace,
  servedFile,
  pageSeams,
  games,
} from '../build.mjs';
import { pictureCheck } from './inject.mjs';

test('the shared walk preserves the separate embed and tagged feature rules', () => {
  const embed = "if (EMBED) drop(); else keep(); const label = 'EMBED', x = !EMBED, y = EMBED ? a : b;";
  assert.equal(withoutEmbed(embed), "keep(); const label = 'EMBED', x = true, y = false ? a : b;");
  for (const [strip, flag, tag] of [[withoutTimestamps, 'gpuTimestamps', 'TIMESTAMPS'], [withoutCompute, 'computeCommands', 'COMPUTE']]) {
    const source = `/* ${tag} */ sideEffect(); /* ${tag}_END */ export const ${flag} = true; if (!${flag}) keep(); const x = ${flag} ? a : b, y = ${flag} || c;`;
    assert.equal(strip(source), `export const ${flag} = false; keep(); const x = b, y = c;`);
  }
});

test('a no-look delivery does not link the look reader refusal adapter', async () => {
  const ledger = JSON.parse(await readFile('game/web/dist/ledger.json', 'utf8'));
  const check = functions => assert(!functions.some(f => f.name === 'exact_game_core::content::raise'), 'unused look reader refusal adapter');
  check(ledger.functions);
  assert.throws(() => check([...ledger.functions, { name: 'exact_game_core::content::raise' }]), /unused look reader/);
});

test('build help spellings print usage without building', async () => {
  for (const args of [['--help'], ['-h'], ['--game', 'missing', '--help'], ['-h', '--check']]) {
    const child = Bun.spawn([process.execPath, 'game/web/build.mjs', ...args], { stdout: 'pipe', stderr: 'pipe' });
    const [code, out, err] = await Promise.all([
      child.exited,
      new Response(child.stdout).text(),
      new Response(child.stderr).text(),
    ]);
    assert.equal(code, 0, err);
    assert.match(out, /^usage: bun game\/web\/build\.mjs /);
    assert(out.includes(`--toolchain ${NIGHTLY}`));
    assert.match(out, /--toolchain nightly .*rolling/);
    assert.doesNotMatch(out, /"build":"plain exports"/);
  }
});

test('page flags change engine branches without rewriting authored names or values', () => {
  const source = `const keys = { KeyA: 'ASSETS', KeyS: 'SOUND', KeyE: 'EMBED', KeyB: 'BRIDGE' }; const args = { ASSETS: 'SOUND', EMBED: 'BRIDGE' }; let pictures = 0, sounds = 0; if (ASSETS) pictures++; if (SOUND) sounds++;`;
  const gated = soundGate(source, true, true);
  assert.deepEqual(new Function(`${gated}; return { keys, args, pictures, sounds };`)(), {
    keys: { KeyA: 'ASSETS', KeyS: 'SOUND', KeyE: 'EMBED', KeyB: 'BRIDGE' }, args: { ASSETS: 'SOUND', EMBED: 'BRIDGE' }, pictures: 1, sounds: 1,
  });
  assert.deepEqual(new Function(`${soundGate(source, false, false)}; return { pictures, sounds };`)(), { pictures: 0, sounds: 0 });
});

test('a real description reaches both deletion-equivalence builds and refuses removed guards', descriptionGuard, 120000);

test('pictured startup composes its first frame with registered sound', async () => {
  const worker = await readFile('game/web/worker.mjs', 'utf8');
  const line = worker.split('\n').find(value => value.includes('return { ...state()'));
  const reply = await new Function('state', 'ASSETS', 'SOUND', 'shown', 'startRefusal', 'describe', `return (async () => { ${line} })()`) (
    () => ({ tick: 0 }), true, true, { digest: 'first', uploads: ['one'] }, null, async () => '',
  );
  assert.deepEqual(reply, { tick: 0, first: 'first', uploads: ['one'], sound: true });
  const seeded = line.replace('...(SOUND ?', '...(!ASSETS && SOUND ?');
  const broken = await new Function('state', 'ASSETS', 'SOUND', 'shown', 'startRefusal', 'describe', `return (async () => { ${seeded} })()`) (
    () => ({}), true, true, { digest: 'first', uploads: [] }, null, async () => '',
  );
  assert.equal(broken.sound, undefined);
});

test('check picture glue rebases every asset fetch and refuses an unchanged seed', async () => {
  const source = await readFile('game/web/assets.mjs', 'utf8');
  const checked = pictureCheck(source);
  assert.match(checked, /new URL\(`\.\.\/assets\/\$\{name\}`/);
  assert.doesNotMatch(checked, /new URL\(`\.\/assets\//);
  assert.throws(() => pictureCheck(source.replace('`./assets/${name}`', '`../assets/${name}`')), /picture check did not rebase/);
});

test('disk capacity uses available blocks and never rounds a refusal up to the limit', async () => {
  const disk = bytes => async path => {
    assert.equal(path, 'C:\\');
    return { bavail: BigInt(bytes), bsize: 1n, bfree: 32n * 1024n ** 3n };
  };
  const limit = 15 * 1024 ** 3;
  await assertFreeSpace('C:\\', disk(limit));
  await assert.rejects(assertFreeSpace('C:\\', disk(limit - 1)), error =>
    error.name === 'DiskCapacityError' && error.message.includes('C:\\') && /14\.99 GiB.*15 GiB.*fix:.*volume/.test(error.message));
});

test('a missing output checks its nearest existing parent and other read errors stop there', async () => {
  const dir = resolve('new', 'page'), parent = dirname(dir), seen = [];
  const denied = Object.assign(Error('unavailable'), { code: 'EACCES' });
  const missing = Object.assign(Error('absent'), { code: 'ENOENT' });
  const read = async path => {
    seen.push(path);
    if (path === dir) throw missing;
    throw denied;
  };
  await assert.rejects(assertFreeSpace(dir, read), error => error.name === 'DiskCapacityError'
    && error.cause === denied && error.message.includes(dir) && /could not be read.*fix:/.test(error.message));
  assert.deepEqual(seen, [dir, parent]);
});

test('served paths stay under a Windows root with path.win32', () => {
  assert.equal(servedFile('C:\\Games\\dist', '/', win32), 'C:\\Games\\dist\\index.html');
  assert.equal(servedFile('C:\\Games\\dist', '/../secret', win32), null);
});

describe('delivery byte table', () => {
  test('a sidecar name inside a game label reports the byte match and keeps the refusal', () => {
    const names = { 0: 'Cast', 1: 'Cast', 2: 'HUD', 3: 'Pose' };
    const check = (text, held = []) => assertNoNames(Buffer.from(text), names, held);
    assert.throws(() => check('Cast a power'), /"Cast" at byte 0.*"Cast a power".*game text.*fix:.*label.*data::shown/);
    assert.throws(() => check('Cast a power\0Pose', ['Cast']), /holds names the sidecar owns: "Pose" at byte 13/);
    assert.throws(() => check('Pose\0⚡ Cast a power\0private', ['Pose']), error => {
      assert.match(error.message, /"Cast" at byte 9.*"⚡ Cast a power"/);
      assert.doesNotMatch(error.message, /private|\0/);
      return true;
    });
    assert.throws(() => check('Cast\0Cast a power'), /"Cast" at byte 0/);
    assert.throws(() => check('Cast'), /data::shown/);
    assert.throws(() => check('A'.repeat(80) + 'Cast' + 'Z'.repeat(80)), /near "A{32}CastZ{32}"/);
    assert.throws(() => assertNoNames(Buffer.from('Élan actif'), { 0: 'Élan' }, []), /"Élan" at byte 0.*"Élan actif"/);
    check('Cast a power', ['Cast']);
    check('HUD');
    assert.throws(() => check('Use a power', ['Cast']), /against the list.*namesHeld/);
    assert.throws(() => check('Cast Pose', ['Pose', 'Cast']), /against the list.*sorted/);
  });

  test('a qualified path suggests checking look registration and reports every changed name', () => {
    const names = { 0: 'Scene', 1: 'Layer', 2: 'Scene', 3: 'Pose' };
    const wasm = Buffer.from('game::Layergame::map::Scenea simulation\0Pose');
    const check = held => assertNoNames(wasm, names, held, NIGHTLY);
    assert.throws(() => check(['Value', 'Pose', 'Moved']), error => {
      assert(error.message.includes(NIGHTLY));
      assert.match(error.message, /Added \["Layer","Scene"\], removed \["Moved","Value"\]/);
      assert.match(error.message, /"Layer" at byte 6.*game::Layergame::map::Scene.*Rust path.*Registrar::named_look.*data::shown/);
      assert.doesNotMatch(error.message, /reword|"Scene" at byte/);
      return true;
    });
    check(['Layer', 'Pose', 'Scene']);
    assert.throws(() => check(['Layer', 'Pose', 'Pose', 'Scene']), /duplicate/);
  });

  test('refuses post capability, shared post code and shader seeds in an effect-free page', () => {
    const bytes = Buffer.alloc(0);
    assertNoPost(['exact_game_render_core::renderer::Renderer::frame', '<alloc::raw_vec::RawVec<exact_game_render_core::frame::ParameterReport> as core::ops::drop::Drop>::drop'], bytes);
    for (const name of ['exact_game_post::Post', 'exact_game_render_core::post::prepare', 'exact_game_render_core::phases::resolved_post_depth', 'exact_game_render_core::snippet::ShaderSnippet', 'exact_game_render_core::snippet::unregistered_helper', '<exact_game_render_core::gpu::Gpu>::release_named', '<exact_game_core::Owner>::ordered_ordinal']) {
      assert.throws(() => assertNoPost([name], bytes), /effect-free wasm links post code/);
    }
    assert.throws(() => assertNoPost([], Buffer.from('struct PostPayload')), /effect-free wasm links post code/);
  });
  test('refuses zero, duplicate, or indexed browser session call drivers', () => {
    const driver = '_RNvMs_CskIaAloGgHFN_18exact_game_sessionNtB4_7Session11call_driver';
    const single = '<exact_game_session::Session<()>>::call_driver';
    assert.throws(() => assertOneCallDriver(demangle([driver]), true), /single-view Session call driver/);
    assert.throws(() => assertOneCallDriver(['<exact_game_session::Session<exact_game_session::views::IndexedViews>>::call_driver'], true), /single-view Session call driver/);
    assertOneCallDriver([single], true);
    assert.throws(() => assertOneCallDriver([], true), /single-view Session call driver/);
    assert.throws(() => assertOneCallDriver([single + '::{closure#0}'], true), /single-view Session call driver/);
    assert.throws(() => assertOneCallDriver([...demangle([driver]), single], true), /single-view Session call driver/);
  });

  test('refuses a seeded ordered-map body over its ceiling', () => {
    assert.doesNotThrow(() => assertKindCeilings({ 'ordered map': { bytes: 12_000 } }));
    assert.throws(
      () => assertKindCeilings({ 'ordered map': { bytes: 12_001 } }),
      /ordered map function bodies are 12001 bytes; the ceiling is 12000.*exact_game_core::data::OrderedMap\b/,
    );
  });

  test('refuses a seeded slice-sort body over its ceiling', () => {
    assert.doesNotThrow(() => assertKindCeilings({ 'slice sort': { bytes: 9_000 } }));
    assert.throws(
      () => assertKindCeilings({ 'slice sort': { bytes: 9_001 } }),
      error => {
        assert.match(error.message, /slice sort function bodies are 9001 bytes; the ceiling is 9000/);
        assert.match(error.message, /exact_game_core::data::shared_sort_by\b.*comparator/);
        assert.match(error.message, /\bshared_sort_by_key\b.*\bu64\b/);
        assert.match(error.message, /Both preserve tie order/);
        return true;
      },
    );
  });

  test('refuses a seeded float-formatting body in a delivery', () => {
    assert.doesNotThrow(() => assertKindCeilings({ 'float formatting': { bytes: 0 } }));
    const kinds = { 'float formatting': { bytes: 1 } };
    assertKindCeilings(kinds, { float: 1 }, Buffer.from('min > max, or either was NaN'));
    assert.throws(
      () => assertKindCeilings(kinds, {}, Buffer.from('score: {:.1}')),
      error => {
        assert.match(error.message, /float formatting function bodies are 1 bytes; the ceiling is 0.*fix:.*format!/);
        assert.doesNotMatch(error.message, /clamp panic/);
        return true;
      },
    );
  });

  test('a single refusal lists each exceeded function budget and its three largest bodies', () => {
    const kinds = {
      'ordered map': { bytes: 12_001 },
      'slice sort': { bytes: 12_376 },
      'float formatting': { bytes: 18_893 },
    };
    const functions = Object.freeze([
      { name: 'other::larger', bytes: 90_000 },
      { name: 'alloc::collections::btree::map::insert', bytes: 12_001 },
      { name: 'core::slice::sort::small', bytes: 76 },
      { name: 'core::slice::sort::third', bytes: 2_300 },
      { name: 'core::slice::sort::first', bytes: 6_000 },
      { name: 'core::slice::sort::second', bytes: 4_000 },
      { name: 'core::fmt::float::float_to_decimal_common_exact::<f32>', bytes: 18_893 },
      { name: '<f32>::clamp', bytes: 45 },
    ]);
    const check = allow => assertKindCeilings(kinds, allow, Buffer.alloc(0), functions);
    assert.throws(() => check({}), error => {
      const text = error.message;
      assert.match(text, /ordered map function bodies are 12001 bytes; the ceiling is 12000.*shared engine index/);
      assert.match(text, /12001 bytes +alloc::collections::btree::map::insert/);
      assert.match(text, /slice sort function bodies are 12376 bytes; the ceiling is 9000.*sort_unstable_by_key.*insertion/);
      assert.match(text, /6000 bytes +core::slice::sort::first.*4000 bytes +core::slice::sort::second.*2300 bytes +core::slice::sort::third/s);
      assert.doesNotMatch(text, /::small|other::larger/);
      assert.match(text, /float formatting function bodies are 18893 bytes; the ceiling is 0.*<f32>::clamp.*runtime bounds.*format!/);
      assert.match(text, /18893 bytes +core::fmt::float::float_to_decimal_common_exact::<f32>/);
      assert.match(text, /<f32>::clamp \(45 bytes\)/);
      assert.doesNotMatch(text, /clamp panic text/);
      return true;
    });
    const covered = { ordered: 12_001, float: 18_893 };
    assert.throws(() => check(covered), error => {
      assert.match(error.message, /slice sort/);
      assert.doesNotMatch(error.message, /ordered map|btree|float formatting|clamp/);
      return true;
    });
    check({ ...covered, sort: 12_376 });
  });

  test('only float clamp symbols or panic text suggest runtime bounds', () => {
    const kinds = { 'float formatting': { bytes: 2 } };
    const check = name => assertKindCeilings(kinds, {}, undefined, [{ name, bytes: 3 }]);
    for (const symbol of ['<f64>::clamp', 'core::f32::<impl f32>::clamp', 'f32::clamp']) {
      assert.throws(() => check(symbol), error => {
        assert(error.message.includes(symbol));
        assert.match(error.message, /runtime bounds.*format!/);
        return true;
      });
    }
    for (const symbol of ['<u32>::clamp', 'game::Point::clamp', 'game::f32::clamp', '<f32>::clamp_factor']) {
      assert.throws(() => check(symbol), error => {
        assert.match(error.message, /format!.*assert_eq!/);
        assert.doesNotMatch(error.message, /clamp|runtime bounds/);
        return true;
      });
    }
  });

  test('stable Wasm reports a sort and a runtime clamp together with their linked bodies', () => {
    const { native } = toolchainEnv({ nightly: false }, process.env);
    const result = Bun.spawnSync(['rustc', '--target', 'wasm32-unknown-unknown', '--crate-type', 'cdylib', '-Copt-level=z', '-Cstrip=debuginfo', '-o', '-', '-'], {
      env: native,
      stdin: Buffer.from(`
        #[no_mangle]
        pub extern "C" fn limit(x: f32, upper: f32) -> f32 { x.clamp(0., upper) }
        #[no_mangle]
        pub fn order(slots: &mut [(u32, u32); 24]) {
            slots.sort_unstable_by_key(|entry| entry.1);
        }
      `),
    });
    assert.equal(result.exitCode, 0, result.stderr.toString());
    const game = { name: 'fixture', allowances: { stable: { sort: 0 } } };
    assert.throws(() => assertCompilerLinks(result.stdout, { game, kind: 'stable' }), error => {
      assert.match(error.message, /slice sort function bodies are [1-9]\d* bytes; the ceiling is 0/);
      assert.match(error.message, /[1-9]\d* bytes +core::slice::sort::/);
      assert.match(error.message, /float formatting function bodies are [1-9]\d* bytes.*min > max, or either was NaN.*fix:.*clamp.*runtime bounds.*assert!\(min <= max.*README\.md/);
      assert.match(error.message, /[1-9]\d* bytes +core::(?:num::imp::flt2dec|fmt::float)::/);
      return true;
    });
  });

  test('classifies a generic by its defining path', () => {
    assert.equal(functionKind('alloc::collections::btree::map::BTreeMap<u32, u32>::insert'), 'ordered map');
    assert.equal(functionKind('core::slice::sort::stable::driftsort_main<u32>'), 'slice sort');
    assert.equal(functionKind('core::num::imp::flt2dec::strategy::dragon::format_shortest'), 'float formatting');
    assert.equal(functionKind('exact_game_render_core::renderer::Renderer::frame'), 'exact-game-render-core');
    assert.equal(functionKind('alloc::vec::Vec<u32>::push'), 'standard generics');
    assert.equal(functionKind('<exact_game_2d::Sprites as exact_game_render_core::Producer>::sync'), 'exact-game-2d');
    assert.equal(functionKind('exact_game_web_fixture::make'), 'exact-game-web-fixture');
    assert.equal(functionKind('<exact_gpu_device::Command>::encode'), 'exact-gpu-device');
  });

  test('a page compresses once and checks the bytes again even for equal-size edits', async () => {
    const root = await mkdtemp(join(tmpdir(), 'exact-game-page-'));
    const file = 'fixture.wasm';
    let calls = 0;
    const measure = body => {
      calls++;
      return { raw: body.length, gzip: gzipSync(body).length, brotli: brotliCompressSync(body).length };
    };
    try {
      await writeFile(join(root, file), 'a');
      const read = pageReader(root, measure);
      const row = await read(file);
      const total = { raw: 1, gzip: gzipSync('a').length, brotli: brotliCompressSync('a').length };
      const table = { files: [row], total };
      await verifyByteTable(root, table, read);
      assert.equal(calls, 1);
      row.gzip++;
      await assert.rejects(verifyByteTable(root, table, read), /byte table files differ/);
      row.gzip--;
      await writeFile(join(root, file), 'b');
      await assert.rejects(verifyByteTable(root, table, read), /fixture.wasm changed/);
      await verifyByteTable(root, table);
      await assert.rejects(verifyByteTable(root, { ...table, total: { ...total, raw: 2 } }), /byte table total differs/);
      await rm(join(root, file));
      await assert.rejects(verifyByteTable(root, table, read), /ENOENT/);
    } finally {
      await rm(root, { recursive: true });
    }
  });

  test('refuses a seeded total that differs from the files on disk', async () => {
    const root = await mkdtemp(join(tmpdir(), 'exact-game-bytes-'));
    try {
      const body = Buffer.from('delivery bytes');
      await writeFile(join(root, 'fixture.wasm'), body);
      const file = { file: 'fixture.wasm', raw: body.length, gzip: gzipSync(body).length, brotli: brotliCompressSync(body).length };
      const table = { files: [file], total: { raw: file.raw, gzip: file.gzip, brotli: file.brotli } };
      await verifyByteTable(root, table);
      await assert.rejects(
        verifyByteTable(root, { ...table, total: { ...table.total, gzip: table.total.gzip + 1 } }),
        /byte table total differs/,
      );
    } finally {
      await rm(root, { recursive: true });
    }
  });
});

test('all refusal tables parse every declaration and refuse missing or duplicate codes', async () => {
  const parsed = await Promise.all(refusalCheckSources(games['lantern-field']).map(async ([p, n]) => [p, await readFile(p, 'utf8'), n]));
  const tables = parsed.map(([, s, n]) => refusalTable(s, n));
  const combined = Object.assign({}, ...tables);
  assert.equal(Object.keys(combined).length, tables.reduce((a, t) => a + Object.keys(t).length, 0), 'codes unique across all crates');
  const [dataTable, webTable, d2Table, renderTable] = tables;
  assert.equal(dataTable.E0010.template, 'min > max, or either was NaN. min = {lo:?}, max = {hi:?}');
  assert.equal(dataTable.E0011.template, 'min > max, or either was NaN. min = {lo:?}, max = {hi:?}');
  assert.deepEqual(d2Table.E0200.arguments, ['w', 'h', 'expected', 'actual']);
  assert.equal(d2Table.E0213.template, 'Order::Y received non-finite y ({y}): keep world positions finite');
  assert.match(renderTable.E0220.template, /Registrar::pose_order/);
  assert.match(renderTable.E0246.template, /draw a range inside the geometry registered/);
  assert.equal(webTable.E0002.template, 'refusal receipt exceeded 1,024 bytes; fix: see the console or reproduce in a development build');
  assert.equal(webTable.E0130.template, '`{name}` and `{other}` have one id; give one a `#[data(name = "…")]` of its own');
  assert.match(combined.E0750.template, /call every scope in every present, in one order/);
  assert.equal(parsed.find(([p]) => p === 'game/core/src/present/scopes.rs')[2], 5);
  assert.match(combined.E0138.template, /list each earlier identity once, directly under the build identity/);
  assert.match(combined.E0300.template, /scale a collider's chain/);
  assert.match(combined.E0325.template, /raise `Limits::PAIRS`/);
  assert.match(combined.E0344.template, /normalize the rotation before steering/);
  assert.match(combined.E0362.template, /must be > 0/);
  assert.match(combined.E0378.template, /clears to a nonfinite colour/);
  assert.match(combined.E0385.template, /give it a `Transform`/);
  assert.match(combined.E0400.template, /precedes/);
  assert.match(combined.E0421.template, /use 1 for the normal field/);
  assert.equal(combined.E0740.template, 'blob name is not allowed; fix: use 1 to 64 ASCII letters, digits, `-`, `_` or `.`, without a leading `.`');
  const [, d2Source, d2Count] = parsed[2], [, renderSource, renderCount] = parsed[3], [, steerSource] = parsed[6];
  assert.throws(() => refusalTable(d2Source.replace('E0213', 'E99999'), d2Count), new RegExp(`expected ${d2Count} refusals`));
  assert.throws(() => refusalTable(d2Source.replace('E0213', 'E0212'), d2Count), /unique/);
  assert.throws(() => refusalTable(renderSource.replace('E0221', 'E0220'), renderCount), /unique/);
  assert.throws(() => refusalTable(steerSource.replace('E0341', 'E0340'), 18), /unique/);
});

test('typed refusal receipts decode integers, signed, hex, nested, formats, text, f32 and f64', async () => {
  const { decodeRefusal } = await import('../refusal.mjs');
  const table = Object.assign(
    {},
    ...(await Promise.all(refusalSources(games['lantern-field']).map(async ([p, n]) => refusalTable(await readFile(p, 'utf8'), n)))),
  );
  const body = (code, args) => {
    const chunks = [Buffer.from(code)];
    for (const [tag, value] of args) {
      chunks.push(Buffer.from([tag]));
      if (tag === 1 || tag === 4) {
        const bytes = Buffer.alloc(8);
        if (tag === 1) bytes.writeBigUInt64LE(BigInt(value));
        else bytes.writeBigInt64LE(BigInt(value));
        chunks.push(bytes);
      } else if (tag === 2) {
        const bytes = Buffer.alloc(4);
        bytes.writeFloatLE(value);
        chunks.push(bytes);
      } else if (tag === 7) {
        const bytes = Buffer.alloc(8);
        bytes.writeDoubleLE(value);
        chunks.push(bytes);
      } else if (tag === 3) {
        const len = Buffer.alloc(4);
        len.writeUInt32LE(Buffer.byteLength(value));
        chunks.push(len, Buffer.from(value));
      } else if (tag === 5) {
        chunks.push(body(value[0], value[1]));
      } else if (tag === 6) {
        const len = Buffer.alloc(4);
        len.writeUInt32LE(value.length);
        chunks.push(len, Buffer.from(value));
      }
    }
    return Buffer.concat(chunks);
  };
  const record = (code, args) => Buffer.concat([Buffer.from([0]), body(code, args)]);
  const accept = bytes => assert.equal(decodeRefusal(bytes, table), 'Sprite tint has alpha below 255 with Blend::Opaque: choose Blend::Alpha');
  const good = record('E0204', [[3, 'Sprite tint']]);
  accept(good);
  assert.throws(() => accept(good.subarray(0, 6)), /invalid refusal argument tag/);
  assert.throws(() => accept(record('E0204', [[3, 'Shape fill']])), /Sprite tint/);
  assert.equal(decodeRefusal(record('E0202', [[1, 8], [1, 7]]), table), 'a sprite shows cell 8 of an atlas of 7 cells: name a cell the atlas has');
  for (const [value, sentence] of [[0.1, '0.1'], [-0, '-0'], [Infinity, 'inf'], [-Infinity, '-inf'], [NaN, 'NaN'], [-1e-30, '-0.000000000000000000000000000001']]) {
    assert.equal(decodeRefusal(record('E0205', [[2, value]]), table), `Shape::Circle radius (${sentence}) must be positive`);
  }
  assert.equal(
    decodeRefusal(record('E0010', [[2, NaN], [2, 0.5]]), table),
    'min > max, or either was NaN. min = NaN, max = 0.5',
  );
  assert.equal(
    decodeRefusal(record('E0011', [[7, -0], [7, 1]]), table),
    'min > max, or either was NaN. min = -0.0, max = 1.0',
  );
  assert.equal(
    decodeRefusal(record('E0114', [[5, ['E0151', [[1, 99], [1, 5]]]]]), table),
    "the save's format is version 99; this build reads 5; fix: load a compatible save",
  );
  assert.equal(
    decodeRefusal(record('E0152', [[1, 0x123n], [1, 0x456n]]), table),
    "the save was made under chance mix 0x0000000000000123; this build's is 0x0000000000000456",
  );
  assert.equal(
    decodeRefusal(
      record('E0159', [[1, 0x44n], [3, ''], [1, 0x11n], [1, 0x22n]]),
      table,
      { '0x0000000000000044': 'clips.Library' },
    ),
    'the content `clips.Library` has digest 0x0000000000000022, but the save names 0x0000000000000011; use the content that wrote the save, or start a new game',
  );
  assert.equal(
    decodeRefusal(record('E0245', [[3, 'probe'], [3, 'color'], [6, [1, 3]], [6, [2]]]), table),
    '`probe` in pass `color` drew geometry of [Float32x2, Float32x4] through a pipeline that reads [Float32x3]: register the pipeline with the geometry\'s layout',
  );
  assert.equal(
    decodeRefusal(record('E0246', [[3, 'probe'], [3, 'color'], [1, 99], [1, 0], [4, -3], [1, 6], [4, 6]]), table),
    '`probe` in pass `color` drew 99 from 0 with base vertex -3 of a geometry of 6 and 6 vertices: draw a range inside the geometry registered',
  );
  assert.equal(
    decodeRefusal(record('E0378', [[3, 'color']]), table),
    'pass `color` clears to a nonfinite colour: use four finite components',
  );
  assert.equal(
    decodeRefusal(record('E0301', [[1, 0], [1, 0], [5, ['E0313', [[5, ['E0302', [[2, -1]]]]]]]]), table),
    'the collider of 0v0 cannot be placed: the shape Sphere { radius: -1.0 } has a length below zero or not finite; give every radius, half height and half extent a finite length of at least zero',
  );
  assert.equal(
    decodeRefusal(record('E0309', [[2, -1]]), table),
    "a ray's greatest distance is -1; give a finite distance of at least zero",
  );
  assert.equal(
    decodeRefusal(record('E0325', [[1, 200], [1, 128]]), table),
    'the trigger pairs would number 200, past the 128 the crate was registered with; raise `Limits::PAIRS` in the type the game registers exact-game-physics-kinematic with (each pair is a key in the nodes of 16 to 32 of the saved pairs, and again in those of their index by higher entity), or give sensors fewer layers to touch',
  );
  assert.equal(
    decodeRefusal(record('E0342', [[3, 'reached'], [2, -0.5]]), table),
    'steer: `reached` is -0.5; pass a finite value >= 0',
  );
  const f32Max = 3.4028234663852886e38;
  assert.equal(
    decodeRefusal(record('E0353', [[1, 0], [7, Math.hypot(f32Max, f32Max)], [7, f32Max]]), table),
    'blend_priority: `steers[0].velocity` speed (481231909652350300000000000000000000000) exceeds `lim.max_speed()` (340282346638528860000000000000000000000); clamp the candidate\'s velocity to `max_speed`',
  );
  assert.equal(
    decodeRefusal(record('E0362', [[3, 'orbit distance'], [2, 0]]), table),
    'orbit distance must be > 0, got 0',
  );
  assert.equal(
    decodeRefusal(record('E0421', []), table),
    'field_scale must be positive; fix: use 1 for the normal field',
  );
});

test('delivery wasm contains no refusal sentence markers and refuses a seeded sentence', async () => {
  const fixture = await readFile('game/web/dist/fixture.wasm');
  assertNoRefusalSentences(fixture);
  const probes = await readFile('game/web/dist/check/probes.wasm');
  assertNoRefusalSentences(probes);
  const seeded = Buffer.concat([fixture, Buffer.from("the save's format is version")]);
  assert.throws(() => assertNoRefusalSentences(seeded), /unsupported save version/);
  const seededCap = Buffer.concat([fixture, Buffer.from('normalize the rotation before steering')]);
  assert.throws(() => assertNoRefusalSentences(seededCap), /steer rotation refusal/);
});

test("each piece of each of the store's fallback refusals, in a buffer of its own, is refused", async () => {
  const source = await readFile('game/store/src/refusal.rs', 'utf8');
  const table = refusalTable(source, 6), markers = [...deliveryRefusalMarkers, ...storeRefusalMarkers(source)];
  // A delivery raises every row from one place, with these arguments in this order.
  for (const [code, row] of Object.entries(table)) assert.deepEqual(row.arguments, ['read_id', 'read', 'held_id', 'held', 'index', 'generation'], code);
  const pieces = Object.entries(table).flatMap(([code, { template }]) => template.split(/\{\w+\}/).filter(p => p.split(/[^a-z]+/).filter(Boolean).length >= 3).map(p => [code, p]));
  assert(pieces.length >= 3 * Object.keys(table).length, `${pieces.length} pieces`);
  for (const [code, piece] of pieces) {
    assert.throws(() => assertNoRefusalSentences(Buffer.from(piece), markers), new RegExp(`store fallback ${code} refusal`), `${code}: ${piece}`);
    // Seeded: the markers of every other table, and the four this replaced, pass a piece the reading found kept.
    assertNoRefusalSentences(Buffer.from(piece), deliveryRefusalMarkers);
  }
  const replaced = [['hold', 'the column it falls back to'], ['with', 'the filter keeps every row the query writes'], ['without', 'the filter leaves the query no row to write'], ['held borrow', 'copy what the read gives out of it']];
  const missed = pieces.filter(([, piece]) => !replaced.some(([, text]) => piece.includes(text)));
  assert(missed.length > 0, 'the replaced markers missed a piece');
});

describe('the delivery toolchain', () => {
  test('the flag overrides the environment and the default is the pinned nightly', () => {
    assert.deepEqual(selectToolchain([], {}), { name: NIGHTLY, nightly: true, kind: 'nightly' });
    assert.deepEqual(selectToolchain([], { EXACT_GAME_WEB_TOOLCHAIN: 'stable' }), { name: 'stable', nightly: false, kind: 'stable' });
    assert.deepEqual(selectToolchain(['--toolchain', 'nightly-2027-01-02'], { EXACT_GAME_WEB_TOOLCHAIN: 'stable' }), { name: 'nightly-2027-01-02', nightly: true, kind: 'nightly' });
    assert.deepEqual(selectToolchain(['--toolchain', 'nightly'], {}), { name: 'nightly', nightly: true, kind: 'nightly' });
    assert.deepEqual(selectToolchain(['--toolchain', 'stable'], { EXACT_GAME_WEB_TOOLCHAIN: NIGHTLY }).name, 'stable');
    for (const name of ['beta', '1.97.0', 'nightly-26-08-21']) {
      assert.throws(() => selectToolchain(['--toolchain', name], {}), /--toolchain stable or --toolchain nightly-YYYY-MM-DD, or set EXACT_GAME_WEB_TOOLCHAIN/);
    }
    assert.throws(() => selectToolchain(['--toolchain'], {}), /neither stable nor a nightly/);
    assert.throws(() => selectToolchain([], { EXACT_GAME_WEB_TOOLCHAIN: '' }), /toolchain "" is neither stable nor a nightly/, 'a set and empty variable is refused as an empty flag is');
  });

  // The acceptance: under RUSTUP_TOOLCHAIN=nightly, `--toolchain stable` runs every command on stable,
  // and a nightly runs only the wasm on it.
  const held = envs => {
    const failures = [], outer = { RUSTUP_TOOLCHAIN: 'nightly', PATH: '/bin' };
    const stable = envs({ name: 'stable', nightly: false }, outer), pinned = envs({ name: NIGHTLY, nightly: true }, outer);
    for (const [name, env] of [['stable native', stable.native], ['stable wasm', stable.wasm], ['nightly native', pinned.native]]) if ('RUSTUP_TOOLCHAIN' in env) failures.push(name);
    if (pinned.wasm.RUSTUP_TOOLCHAIN !== NIGHTLY) failures.push('nightly wasm');
    if (stable.native.PATH !== '/bin') failures.push('the rest of the environment');
    return failures;
  };
  test('every command but the nightly wasm runs on stable, whatever RUSTUP_TOOLCHAIN says', () => {
    assert.deepEqual(held(toolchainEnv), []);
  });
  test('refuses a seeded build whose native commands inherit RUSTUP_TOOLCHAIN', () => {
    const inherits = (toolchain, env) => ({ native: env, wasm: toolchainEnv(toolchain, env).wasm });
    assert.deepEqual(held(inherits), ['stable native', 'nightly native']);
  });

  test('a seed that names no seeded failure is refused, naming the known ones', async () => {
    const { seeds } = await import('./browser.mjs');
    assertSeed('panic', seeds);
    assert.throws(() => assertSeed('typo', seeds), /--seed "typo" names no seeded failure; fix: name one of .*encoder-token/);
    assert.throws(() => assertSeed(undefined, seeds), /--seed "" names no seeded failure/);
  });

  test('the build, the Miri unit and the root web build name one nightly, and a seeded difference is refused', async () => {
    const miri = await readFile('loop/tables/units/engine-game-miri.toml', 'utf8');
    const web = await readFile('tools/browser/cargo-check.mjs', 'utf8');
    assertToolchainsAgree(miri, web);
    assert.throws(() => assertToolchainsAgree(miri.replace(NIGHTLY, 'nightly-2026-09-01'), web), /the pinned nightly differs/);
    assert.throws(() => assertToolchainsAgree(miri, web.replace(`'${NIGHTLY}'`, "'nightly-2026-09-01'")), /the pinned nightly differs/);
    const unit = await readFile('loop/tables/units/engine-game-web-browser.toml', 'utf8');
    assert.match(unit, new RegExp(`rustup run ${NIGHTLY} `), 'the browser unit requires the pinned nightly');
  });
});

describe('the recorded reading', () => {
  const row = { total: 200_000, grow: [] };
  test('holds at and just under its record', () => {
    assertRecorded(200_000, row, 'nightly', 201_000);
    assertRecorded(200_000 - 1024, row, 'nightly', 201_000);
    assertRecorded(200_100, { total: 200_000, grow: [{ bytes: 100, for: 'the second view' }] }, 'nightly', 201_000);
  });
  test('refuses a seeded build that grows without an entry, and names both ways out', () => {
    assert.throws(() => assertRecorded(200_513, row, 'nightly', 201_000), /513 over its record of 200000 \(512 are allowed for where the tree is checked out\); fix: remove the bytes, or add \{"bytes": 513, "for": "what they buy"\} to nightly.grow/);
    assertRecorded(200_512, row, 'nightly', 201_000);
  });
  test('refuses a missing row, naming the row to add, and a seeded grow entry that is not one', () => {
    assert.equal(recordedRow({ nightly: row }, 'nightly', 'its command'), row);
    assert.throws(() => recordedRow({ stable: row }, 'nightly', 'bun game/web/build.mjs --game a --record'), /has no "nightly" row; fix: run bun game\/web\/build\.mjs --game a --record, which records this reading as its row/);
    for (const entry of [{ bytes: 0, for: 'x' }, { bytes: 1.5, for: 'x' }, { bytes: '3', for: 'x' }, { bytes: 3, for: ' ' }, { bytes: 3, for: 5 }, { bytes: 3 }]) {
      assert.throws(() => recordedRow({ nightly: { total: 1, grow: [entry] } }, 'nightly', 1), /grow entry needs a positive integer of bytes and a sentence/, JSON.stringify(entry));
    }
    assert.throws(() => recordedRow({ nightly: { total: '1', grow: [] } }, 'nightly', 1), /needs a positive integer total/);
  });
  test('a real description refuses a missing recorded row and a removed lookup', missingRowGuard, 120000);
  test('the first record above its tier needs a numeric allowance before either record is written', recordGuard, 120000);
  test('refuses a seeded record left high, and names the number to write', () => {
    assert.throws(() => assertRecorded(198_975, row, 'stable'), /1025 under its record of 200000; fix: write "total": 198975, "grow": \[\] for stable/);
  });
  test("a tier's limit is its ceiling, the row's allowance and the record's slack, at each limit and one byte past", () => tierBoundaries(assertRecorded));
  test('a seeded tier limit without the slack is refused at the limit', async () => {
    const source = await readFile('game/web/build.mjs', 'utf8');
    const seeded = source.replace('+ (row?.tierAllowance?.bytes ?? 0) + SLACK;', '+ (row?.tierAllowance?.bytes ?? 0);');
    assert.notEqual(seeded, source, 'the seed changes the limit');
    const dir = await mkdtemp(join(tmpdir(), 'tier-seed-')), file = join(dir, 'build.mjs');
    try {
      await writeFile(file, importsAt(seeded, resolve('game/web/build.mjs')));
      const { assertRecorded: seededRecorded } = await import(file);
      assert.throws(() => tierBoundaries(seededRecorded), /over its tier's limit/);
    } finally { await rm(dir, { recursive: true, force: true }); }
  });
});

// A row over its tier and the bytes it is allowed above it, with why: raising one is an edit to this table.
// Each is today's excess rounded up to the next kibibyte. `--record` never writes one for an existing row.
const ALLOWANCES = {
  "nightly": [9216, "multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "stable": [33792, "the stable toolchain's prebuilt std, with the panic messages, panic locations and formatting that the pinned nightly's delivery leaves out of the std it builds, and the store's Transform fallback and decode budget and the renderer's restored reads, which every page links, and the merged arrival of a whole crop into each index, the one index of ownership and the edited wake of a scope (LLP 1183.008.004), which every page that presents looks links, and the store's coded fallback refusals, and the look index in bands and the crop's fused scope (LLP 1183.008.004), which every page that presents looks links, and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and touch controls whose held contact a capability keeps, saving and hashing nothing while no contact is held (LLP 1183.014), and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "lantern-field": [29696, "every capability crate the tier admits, linked with Lantern Field's own rules and content, reads over the tier's budget for those crates, and the store's Transform fallback and decode budget and the renderer's restored reads, which every page links, and the merged arrival of a whole crop into each index, the one index of ownership and the edited wake of a scope (LLP 1183.008.004), which every page that presents looks links, and the store's coded fallback refusals, and the simulation's readers computing from the admitted world pose (LLP 1183.005 P2), which a page links with each reader it uses, and the look index in bands and the crop's fused scope (LLP 1183.008.004), which every page that presents looks links, and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and packed pose runs and exact near-unit quaternion normalization, and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "lantern-field-stable": [72704, "the stable toolchain's prebuilt std, with the panic messages, panic locations and formatting that the pinned nightly's delivery leaves out of the std it builds, over Lantern Field's own excess on nightly, and the store's Transform fallback and decode budget and the renderer's restored reads, which every page links, and the merged arrival of a whole crop into each index, the one index of ownership and the edited wake of a scope (LLP 1183.008.004), which every page that presents looks links, and the store's coded fallback refusals, and the simulation's readers computing from the admitted world pose (LLP 1183.005 P2), which a page links with each reader it uses, and the look index in bands and the crop's fused scope (LLP 1183.008.004), which every page that presents looks links, and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "sounding-nightly": [7168, "multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "sounding-stable": [43008, "the stable toolchain's prebuilt std, with the panic messages, panic locations and formatting that the pinned nightly's delivery leaves out of the std it builds, and the store's Transform fallback and decode budget and the renderer's restored reads, which every page links, and the merged arrival of a whole crop into each index, the one index of ownership and the edited wake of a scope (LLP 1183.008.004), which every page that presents looks links, and the simulation's readers computing from the admitted world pose (LLP 1183.005 P2), which a page links with each reader it uses, and the look index in bands and the crop's fused scope (LLP 1183.008.004), which every page that presents looks links, and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and the record writer and pose notifier a renderer selects at registration (LLP 1183.013), and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "belfry-stable": [37888, "the stable toolchain's prebuilt std, with the panic messages, panic locations and formatting that the pinned nightly's delivery leaves out of the std it builds, and the store's Transform fallback and decode budget and the renderer's restored reads, which every page links, and the merged arrival of a whole crop into each index, the one index of ownership and the edited wake of a scope (LLP 1183.008.004), which every page that presents looks links, and the simulation's readers computing from the admitted world pose (LLP 1183.005 P2), which a page links with each reader it uses, and the look index in bands and the crop's fused scope (LLP 1183.008.004), which every page that presents looks links, and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and a sound heard through a filter or by a distance model, and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "drift-kept-nightly": [11264, "multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "drift-kept-stable": [35840, "the stable toolchain's prebuilt std, with the panic messages, panic locations and formatting that the pinned nightly's delivery leaves out of the std it builds, and the store's Transform fallback and decode budget and the renderer's restored reads, which every page links, and the merged arrival of a whole crop into each index, the one index of ownership and the edited wake of a scope (LLP 1183.008.004), which every page that presents looks links, and the store's coded fallback refusals, and the look index in bands and the crop's fused scope (LLP 1183.008.004), which every page that presents looks links, and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and the record writer and pose notifier a renderer selects at registration (LLP 1183.013), and touch controls whose held contact a capability keeps, saving and hashing nothing while no contact is held (LLP 1183.014), and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "sounding-kept-nightly": [8192, "multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "sounding-kept-stable": [44032, "the stable toolchain's prebuilt std, with the panic messages, panic locations and formatting that the pinned nightly's delivery leaves out of the std it builds, and the store's Transform fallback and decode budget and the renderer's restored reads, which every page links, and the merged arrival of a whole crop into each index, the one index of ownership and the edited wake of a scope (LLP 1183.008.004), which every page that presents looks links, and the store's coded fallback refusals, and the look index in bands and the crop's fused scope (LLP 1183.008.004), which every page that presents looks links, and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and a sound heard through a filter or by a distance model, and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "host-count-nightly": [12288, "the merged arrival of a whole crop into each index, the one index of ownership and the edited wake of a scope (LLP 1183.008.004), which every page that presents looks links, and the simulation's readers computing from the admitted world pose (LLP 1183.005 P2), which a page links with each reader it uses, and the look index in bands and the crop's fused scope (LLP 1183.008.004), which every page that presents looks links, and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and the record writer and pose notifier a renderer selects at registration (LLP 1183.013), and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "host-count-stable": [35840, "the stable toolchain's prebuilt std, with the panic messages, panic locations and formatting that the pinned nightly's delivery leaves out of the std it builds, and the store's Transform fallback and decode budget and the renderer's restored reads, which every page links, and the merged arrival of a whole crop into each index, the one index of ownership and the edited wake of a scope (LLP 1183.008.004), which every page that presents looks links, and the store's coded fallback refusals, and the look index in bands and the crop's fused scope (LLP 1183.008.004), which every page that presents looks links, and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "plant-life-nightly": [73728, "the store's Transform fallback and decode budget and the renderer's restored reads, which every page links, and the merged arrival of a whole crop into each index, the one index of ownership and the edited wake of a scope (LLP 1183.008.004), which every page that presents looks links, and the simulation's readers computing from the admitted world pose (LLP 1183.005 P2), which a page links with each reader it uses, and the look index in bands and the crop's fused scope (LLP 1183.008.004), which every page that presents looks links, and a model's material draws five pictures from one text (LLP 1183.007 L6), and a sound heard through a filter or by a distance model, and the record writer and pose notifier a renderer selects at registration (LLP 1183.013), and clustered local lamps, 3D particles, sky clouds, procedural PBR patterns, ShadowQuality::High, bilateral GTAO, multi-view session and storage evolution, and LLP 1232 updates"],
  "plant-life-stable": [131072, "the stable toolchain's prebuilt std, with the panic messages, panic locations and formatting that the pinned nightly's delivery leaves out of the std it builds, and the bloom and the garden's glow this game registers, and the store's Transform fallback and decode budget and the renderer's restored reads, which every page links, and the merged arrival of a whole crop into each index, the one index of ownership and the edited wake of a scope (LLP 1183.008.004), which every page that presents looks links, and the store's coded fallback refusals, and the look index in bands and the crop's fused scope (LLP 1183.008.004), which every page that presents looks links, and a sound heard through a filter or by a distance model, and the record writer and pose notifier a renderer selects at registration (LLP 1183.013), and clustered local lamps, 3D particles, sky clouds, procedural PBR patterns, ShadowQuality::High, bilateral GTAO, multi-view session and storage evolution, and LLP 1232 updates"],
  "look-rows-plain-stable": [16384, "the store's Transform fallback and decode budget and the renderer's restored reads, which every page links, and the merged arrival of a whole crop into each index, the one index of ownership and the edited wake of a scope (LLP 1183.008.004), which every page that presents looks links, and the store's coded fallback refusals, and the look index in bands and the crop's fused scope (LLP 1183.008.004), which every page that presents looks links, and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "look-rows-stable": [17408, "the store's Transform fallback and decode budget and the renderer's restored reads, which every page links, and the merged arrival of a whole crop into each index, the one index of ownership and the edited wake of a scope (LLP 1183.008.004), which every page that presents looks links, and the simulation's readers computing from the admitted world pose (LLP 1183.005 P2), which a page links with each reader it uses, and the look index in bands and the crop's fused scope (LLP 1183.008.004), which every page that presents looks links, and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and the record writer and pose notifier a renderer selects at registration (LLP 1183.013), and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "cairn-nightly": [11264, "multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates The spatial solver keeps sliding capsules supported across concave mesh creases (LLP 1188)."],
  "wharf-stable": [8192, "multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "cairn-stable": [44032, "the stable toolchain's prebuilt std, with the panic messages, panic locations and formatting that the pinned nightly's delivery leaves out of the std it builds, the spatial physics' free tumble and its sweep, and the store's Transform fallback and decode budget and the renderer's restored reads, which every page links, and the merged arrival of a whole crop into each index, the one index of ownership and the edited wake of a scope (LLP 1183.008.004), which every page that presents looks links, and the rigid tiers' continuous sweep and a held kinematic root's sleepers (LLP 1188 D4), and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and packed pose runs and exact near-unit quaternion normalization, and the rigid-body solver's whole-pack contact paths, and the record writer and pose notifier a renderer selects at registration (LLP 1183.013), and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates The spatial solver keeps sliding capsules supported across concave mesh creases (LLP 1188)."],
  "lantern-isle-nightly": [25600, "Spatial rigid-body contacts, terrain queries, the baked crate and the falling lantern exceed the whole-game tier., and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and the rigid-body solver's whole-pack contact paths, and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates The spatial solver keeps sliding capsules supported across concave mesh creases (LLP 1188)."],
  "lantern-isle-stable": [58368, "Spatial rigid-body contacts, terrain queries, the baked crate and the falling lantern include stable sorting and panic code., and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and the rigid-body solver's whole-pack contact paths, and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates The spatial solver keeps sliding capsules supported across concave mesh creases (LLP 1188)."],
  "starter-2d-stable": [20480, "the stable toolchain's prebuilt std, with the panic messages, panic locations and formatting that the pinned nightly's delivery leaves out of the std it builds, and multi-view session scheduling, storage evolution, render-core scheduled passes and capability admission, and LLP 1232 web runtime updates"],
  "greybox-stable": [40960, "the stable toolchain's prebuilt std, with the panic messages, panic locations and formatting that the pinned nightly's delivery leaves out of the std it builds, and the admitted pose in the vertex stage and at the readers that describe what is drawn (LLP 1183.005 P2), and a sound heard through a filter or by a distance model, and captured pointer motion through the device rules, and the record writer and pose notifier a renderer selects at registration (LLP 1183.013), and touch controls whose held contact a capability keeps, saving and hashing nothing while no contact is held (LLP 1183.014), and 3D lighting presets, sky clouds, procedural PBR patterns, ShadowQuality::High, bilateral GTAO, multi-view session and storage evolution, and LLP 1232 updates"],
  "plant-life-contract-web-nightly": [72704, "Plant Life lit 3D world with shadows, clustered lamps, bloom, and single-source Contract HUD JSON projector (LLP 1225.003), and procedural PBR patterns, sky clouds, ShadowQuality::High, bilateral GTAO, denoised ContactShadows, and LLP 1232 runtime updates"],
  "plant-life-contract-web-stable": [131072, "the stable toolchain's prebuilt std, with the panic messages, panic locations and formatting that the pinned nightly's delivery leaves out of the std it builds, and Plant Life lit 3D world with shadows, clustered lamps, bloom, and single-source Contract HUD JSON projector (LLP 1225.003), and procedural PBR patterns, sky clouds, ShadowQuality::High, bilateral GTAO, denoised ContactShadows, and LLP 1232 runtime updates"],
  "starter-3d-low-stable": [20480, "The stable toolchain ships panic locations and formatting from the prebuilt standard library alongside the courtyard's lit materials and two sun maps."],
  "starter-3d-stable": [36864, "the stable toolchain's prebuilt std, with the panic messages, panic locations and formatting that the pinned nightly's delivery leaves out of the std it builds, and procedural PBR surface patterns, animated water, sky clouds, backlit foliage translucency, beveled/architectural Shape builders, ShadowQuality::High, horizon-based GTAO, and ContactShadows in starter-3d, and LLP 1232 multi-pass bilateral GTAO, denoised ContactShadows, capability admission, and compressed-texture pipeline updates"],
  "vector-swarm-contract-web-nightly": [53248, "Vector Swarm compute-culled DrawIndexedIndirect overlay, exact-gpu-painter Slice 2 EXGL glyph atlas + GPU two-pass Gaussian blur WGSL, and WebCanvas2D OffscreenCanvas OS text bridge"],
  "vector-swarm-contract-web-stable": [80896, "the stable toolchain's prebuilt std with panic messages and formatting, plus Vector Swarm compute-culled DrawIndexedIndirect overlay, exact-gpu-painter Slice 2 EXGL glyph atlas + GPU two-pass Gaussian blur WGSL, and WebCanvas2D OffscreenCanvas OS text bridge"],
};
const recordOf = row => row.total + row.grow.reduce((n, g) => n + g.bytes, 0);
async function recordedPages() {
  const records = JSON.parse(await readFile('game/web/bytes-recorded.json', 'utf8')), pages = [];
  for (const name of Object.keys(games)) {
    const page = await selectGame(['--game', name]); pages.push(page);
    if (name === 'starter-3d') {
      const other = process.env.EXACT_3D_QUALITY === 'low' ? 'high' : 'low';
      pages.push({ ...page, record: qualityRecord(name, other) });
    }
    if (page.check?.instrument) pages.push(await selectGame(['--game', name, '--check', '--store']));
  }
  const rows = pages.flatMap(page => ['nightly', 'stable'].map(kind => {
    const key = recordKindFor(page, kind);
    return { key, row: recordedRow(records, key, 'record it'), ceiling: page.ceiling };
  }));
  return { records, rows };
}
// What a table of allowances and the records disagree on; nothing when they agree.
function allowancesHeld(records, rows, table) {
  const failures = [];
  for (const { key, row, ceiling } of rows) {
    const stated = row.tierAllowance && [row.tierAllowance.bytes, row.tierAllowance.for];
    if (JSON.stringify(stated) !== JSON.stringify(table[key])) failures.push(`${key} states ${JSON.stringify(stated)}, and the table ${JSON.stringify(table[key])}`);
    if (recordOf(row) + SLACK > tierLimit(ceiling, row)) failures.push(`${key}'s record and its slack are over its tier's limit`);
  }
  for (const key of Object.keys(table)) if (!rows.some(r => r.key === key)) failures.push(`the table names ${key}, which no page records`);
  if (rows.length !== Object.keys(records).length) failures.push('a recorded row belongs to no page and toolchain');
  return failures;
}
function tierBoundaries(assertRecorded) {
  const allowance = { bytes: 2048, for: 'a seeded allowance' }, limit = CEILING + 2048 + SLACK;
  // The tier binds: a record high enough that its own check passes past the tier's limit.
  const high = { total: limit + 100, grow: [], tierAllowance: allowance };
  assertRecorded(limit, high, 'stable');
  assert.throws(() => assertRecorded(limit + 1, high, 'stable'), /1 byte over its tier's limit: the ceiling of 163840, its tierAllowance of 2048 and 512 for where the tree is checked out; fix: remove the bytes/);
  // The record binds: one byte over the record passes both, its slack past it is refused by the record.
  const at = { total: CEILING + 1024, grow: [{ bytes: 100, for: 'a seeded entry' }], tierAllowance: allowance };
  assertRecorded(CEILING + 1124 + 1, at, 'stable'); assertRecorded(CEILING + 1124 + SLACK, at, 'stable');
  assert.throws(() => assertRecorded(CEILING + 1124 + SLACK + 1, at, 'stable'), /513 over its record of 164964/);
  // A row with no allowance: its tier's ceiling and the slack.
  const plain = { total: CEILING, grow: [] };
  assertRecorded(CEILING + SLACK, plain, 'nightly');
  assert.throws(() => assertRecorded(CEILING + SLACK + 1, { total: CEILING + 1000, grow: [] }, 'nightly'), /1 byte over its tier's limit: the ceiling of 163840 and 512/);
  for (const bad of [{ bytes: 1000, for: 'x' }, { bytes: 1024, for: ' ' }, { bytes: 1024 }, 1024]) assert.throws(() => recordedRow({ stable: { ...plain, tierAllowance: bad } }, 'stable', 'build'), /tierAllowance needs whole kibibytes and a reason/, JSON.stringify(bad));
}

describe('game selection and allowances', () => {
  test('a renamed 3D game keeps a separate record for each quality and toolchain', () => {
    const page = quality => ({ name: 'courtyard', record: qualityRecord('courtyard', quality) });
    for (const kind of ['nightly', 'stable']) {
      assert.equal(recordKindFor(page('high'), kind), `courtyard-${kind}`);
      assert.equal(recordKindFor(page('low'), kind), `courtyard-low-${kind}`);
    }
  });
  test('every row over its tier states the allowance the table holds, and no other row states one', async () => {
    const { records, rows } = await recordedPages();
    assert.deepEqual(allowancesHeld(records, rows, ALLOWANCES), []);
  });
  test('a seeded allowance raised in the records alone is refused, and so is one dropped', async () => {
    const { records, rows } = await recordedPages(), raised = rows.find(r => r.key === 'stable');
    raised.row = { ...raised.row, tierAllowance: { ...raised.row.tierAllowance, bytes: raised.row.tierAllowance.bytes + 1024 } };
    assert.match(allowancesHeld(records, rows, ALLOWANCES).join(), /stable states \[\d+,/);
    raised.row = { ...raised.row, tierAllowance: undefined };
    assert.match(allowancesHeld(records, rows, ALLOWANCES).join(), /stable states undefined/);
  });
  test("a page one byte over its record passes its record's check and its tier's", async () => {
    for (const { key, row, ceiling } of (await recordedPages()).rows) assertRecorded(recordOf(row) + 1, row, key, ceiling);
  });

  test('selects a game by name or directory, keeps its record rows, and refuses no game or an unknown one', async () => {
    await assert.rejects(selectGame([]), /no game named; fix: pass --game /);
    const lf = await selectGame(['--game', 'lantern-field']);
    assert.deepEqual([lf.name, lf.ceiling, lf.record], ['lantern-field', TIERS.capabilities.ceiling, { nightly: 'lantern-field', stable: 'lantern-field-stable' }]);
    assert.equal((await selectGame(['--game', 'game/fixtures/lantern-field/'])).name, 'lantern-field');
    const records = JSON.parse(await readFile('game/web/bytes-recorded.json', 'utf8'));
    const stableRow = recordedRow(records, 'lantern-field-stable', 'its command');
    const stableLimit = stableRow.total + stableRow.grow.reduce((n, g) => n + g.bytes, 0);
    assertRecorded(stableLimit, stableRow, 'lantern-field-stable', lf.ceiling);
    assert.throws(
      () => assertRecorded(stableLimit + 513, stableRow, 'lantern-field-stable', lf.ceiling),
      /over its record/,
      'a seeded stable lantern-field build over its row is refused',
    );
    await assert.rejects(selectGame(['--game', 'other']), /unknown game "other"; fix: pass --game .*lantern-field.*the directory of a page\.mjs/);
  });

  test('a page\'s allowances by toolchain hold its kinds, and a seeded growth over one is refused', async () => {
    const { allowances } = await selectGame(['--game', 'lantern-field']);
    assert.doesNotThrow(() => assertKindCeilings({ 'ordered map': { bytes: 12_000 } }, allowances.nightly));
    assert.throws(() => assertKindCeilings({ 'ordered map': { bytes: 12_001 } }, allowances.nightly), /ordered map function bodies/);
    assert.doesNotThrow(() => assertKindCeilings({ 'slice sort': { bytes: allowances.stable.sort }, 'float formatting': { bytes: allowances.stable.float } }, allowances.stable));
    assert.throws(() => assertKindCeilings({ 'slice sort': { bytes: allowances.stable.sort + 1 } }, allowances.stable), /slice sort function bodies/);
    assert.throws(() => assertKindCeilings({ 'float formatting': { bytes: allowances.stable.float + 1 } }, allowances.stable), /float formatting function bodies/);
    assert.throws(() => assertKindCeilings({ 'float formatting': { bytes: 1 } }, allowances.nightly), /float formatting function bodies/);
  });
});

test('both delivery wasms hold no name the sidecar owns but those listed, and a seeded name is refused', async () => {
  const fixture = await readFile('game/web/dist/fixture.wasm');
  const names = JSON.parse(await readFile('game/web/dist/names.json', 'utf8'));
  const fixtureMeta = JSON.parse(await readFile('game/web/dist/bytes.json', 'utf8'));
  const drift = await selectGame(['--game', 'drift']), driftHeld = drift.namesHeld[fixtureMeta.toolchain.name === 'stable' ? 'stable' : 'nightly'];
  assert(Object.values(names).includes('Drifter') && Object.values(names).includes('Pressed'), 'the sidecar names types and variants');
  assertNoNames(fixture, names, driftHeld);
  assert.throws(() => assertNoNames(Buffer.concat([fixture, Buffer.from('Glow')]), names, driftHeld), /holds names the sidecar owns: .*Glow/);
  assert.throws(() => assertNoNames(fixture, names, [...driftHeld, 'Glow']), /against the list/, 'a name gone while listed is refused');

  const lfFixture = await readFile('game/fixtures/lantern-field/web/dist/fixture.wasm');
  const lfNames = JSON.parse(await readFile('game/fixtures/lantern-field/web/dist/names.json', 'utf8'));
  const lfMeta = JSON.parse(await readFile('game/fixtures/lantern-field/web/dist/bytes.json', 'utf8'));
  const lf = await selectGame(['--game', 'lantern-field']), lfHeld = lf.namesHeld[lfMeta.toolchain.name === 'stable' ? 'stable' : 'nightly'];
  assert(Object.values(lfNames).includes('Lantern') && Object.values(lfNames).includes('Moth'), 'lantern-field sidecar names its types');
  assertNoRefusalSentences(lfFixture);
  assertNoNames(lfFixture, lfNames, lfHeld);
  assert.throws(
    () => assertNoNames(Buffer.concat([lfFixture, Buffer.from('BellRing')]), lfNames, lfHeld),
    /holds names the sidecar owns: .*BellRing/,
    'a seeded name left in lantern-field wasm is refused',
  );
  assert.throws(
    () => assertNoNames(lfFixture, lfNames, [...lfHeld, 'BellRing']),
    /against the list/,
    'a stale name in the page\'s namesHeld is refused',
  );
});

describe('stable delivery name checking through the build path', () => {
  const runBuild = async (args, inspect) => {
    const dir = await mkdtemp(join(tmpdir(), 'exact-game-stable-names-'));
    try {
      const child = Bun.spawn([process.execPath, 'game/web/build.mjs', ...args], {
        stdout: 'pipe',
        stderr: 'pipe',
        env: { ...process.env, GAME_WEB_DIST: dir, CARGO_BUILD_JOBS: '4' },
      });
      const [code, out, err] = await Promise.all([
        child.exited,
        new Response(child.stdout).text(),
        new Response(child.stderr).text(),
      ]);
      const extra = inspect && code === 0 ? await inspect(dir) : null;
      return { code, out, err, extra };
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  };

  test('refuses a sidecar name seeded into the stable lantern-field wasm through build.mjs', async () => {
    const lfHeldStable = (await selectGame(['--game', 'lantern-field'])).namesHeld.stable;
    const clean = await runBuild(['--game', 'lantern-field', '--toolchain', 'stable', '--check'], async dir => {
      const lfNames = JSON.parse(await readFile(join(dir, 'names.json'), 'utf8'));
      const lfWasm = await readFile(join(dir, 'fixture.wasm'));
      assert(Object.values(lfNames).includes('BellRing'), 'BellRing is owned by the lantern-field sidecar');
      assert.throws(
        () => assertNoNames(lfWasm, lfNames, [...lfHeldStable, 'BellRing']),
        /against the list/,
        'a stale name in the stable namesHeld is refused',
      );
    });
    assert.equal(clean.code, 0, `clean stable lantern-field build failed:\n${clean.err}`);
    const seeded = await runBuild(['--game', 'lantern-field', '--toolchain', 'stable', '--check', '--seed-name', 'BellRing']);
    assert.notEqual(seeded.code, 0, 'stable lantern-field build must refuse a seeded sidecar name');
    assert.match(seeded.err, /delivery wasm holds names the sidecar owns:.*BellRing/);
  }, 120_000);

  test('refuses a sidecar name seeded into the stable drift wasm through build.mjs', async () => {
    const driftHeldStable = (await selectGame(['--game', 'drift'])).namesHeld.stable;
    const clean = await runBuild(['--game', 'drift', '--toolchain', 'stable', '--check'], async dir => {
      const names = JSON.parse(await readFile(join(dir, 'names.json'), 'utf8'));
      const wasm = await readFile(join(dir, 'fixture.wasm'));
      await checkColumns('stable', join(dir, 'check/probes.wasm'));
      assert(Object.values(names).includes('Glow'), 'Glow is owned by the drift sidecar');
      assert.throws(
        () => assertNoNames(wasm, names, [...driftHeldStable, 'Glow']),
        /against the list/,
        'a stale name in the stable namesHeld is refused',
      );
    });
    assert.equal(clean.code, 0, `clean stable drift build failed:\n${clean.err}`);
    const seeded = await runBuild(['--game', 'drift', '--toolchain', 'stable', '--check', '--seed-name', 'Glow']);
    assert.notEqual(seeded.code, 0, 'stable drift build must refuse a seeded sidecar name');
    assert.match(seeded.err, /Checked stable Wasm .*Added \["Glow"\]/);
    assert.match(seeded.err, /delivery wasm holds names the sidecar owns:.*Glow/);
  }, 120_000);
});

describe('delivery JavaScript bundling and minification', () => {
  const runBuild = async (args, previousStore = false, dir = null) => {
    dir ??= await mkdtemp(join(tmpdir(), 'exact-game-js-min-'));
    if (previousStore) {
      const prior = await runBuild([...args, '--store'], false, dir);
      assert.equal(prior.code, 0, prior.err);
    }
    const child = Bun.spawn([process.execPath, 'game/web/build.mjs', ...args], {
      stdout: 'pipe',
      stderr: 'pipe',
      env: { ...process.env, GAME_WEB_DIST: dir, CARGO_BUILD_JOBS: '4' },
    });
    const [code, out, err] = await Promise.all([
      child.exited,
      new Response(child.stdout).text(),
      new Response(child.stderr).text(),
    ]);
    return { dir, code, out, err };
  };

  test('refuses an unminified or unbundled delivery module, and refuses --seed-unminified through build.mjs', async () => {
    const hostSrc = await readFile('game/web/host.mjs', 'utf8');
    assert.throws(() => assertMinifiedJs('host.mjs', hostSrc), /unbundled or external import/);
    const plainUnminified = 'export function hello(value) {\n  // comment\n  const doubled = value * 2;\n  return doubled;\n}\n';
    assert.throws(() => assertMinifiedJs('plain.mjs', plainUnminified), /is not minified/);
    const builtHost = await readFile('game/web/dist/host.mjs', 'utf8');
    const builtWorker = await readFile('game/web/dist/worker.mjs', 'utf8');
    assertMinifiedJs('host.mjs', builtHost);
    assertMinifiedJs('worker.mjs', builtWorker);
    const seeded = await runBuild(['--game', 'drift', '--check', '--seed-unminified']);
    try {
      assert.notEqual(seeded.code, 0, 'delivery build with --seed-unminified must fail');
      assert.match(seeded.err, /is not minified/);
    } finally {
      await rm(seeded.dir, { recursive: true, force: true });
    }
  }, 120_000);

  test('a subscriber in retained or later-written distribution files is refused', subscriberGuard, 600_000);
  test('a delivery scans build-written text assets as bytes', textAssetGuard, 600_000);

  test('preserves message names, fields, named exports, dynamic import() chunks and refuses seeded omissions', async () => {
    const all = JSON.parse(await readFile('game/web/messages.json', 'utf8'));
    // Drift does not sound: its bundles carry no sound message.
    const messages = protocolOf(all);
    const hostCode = await readFile('game/web/dist/host.mjs', 'utf8');
    const workerCode = await readFile('game/web/dist/worker.mjs', 'utf8');
    const workerExports = ['bindEncoder', 'encodeWire', 'decodeReplies', 'decodeReport', 'encode', 'input', 'argumentsShape', 'seed'];
    assertDeliveryPreserved(hostCode, workerCode, messages, ['open'], workerExports);
    assert.throws(
      () => assertDeliveryPreserved(hostCode.replace(/\bopen\b/g, 'x'), workerCode, messages, ['open'], workerExports),
      /host\.mjs lost exports.*open/,
    );
    assert.throws(
      () => assertDeliveryPreserved(hostCode, workerCode.replace(/\bbarrier\b/g, 'x'), messages, ['open'], workerExports),
      /worker\.mjs lost message names or fields.*barrier/,
    );
    // Item 3 (check-first): seeds built through rolldown with the protocol table left intact.
    const rawWorker = soundGate(await readFile('game/web/worker.mjs', 'utf8'), false);
    const rawSources = {
      './schema.mjs': 'export const input = {}; export const argumentsShape = {}; export const tickRate = 60; export const seed = 1n;\n',
      './protocol.mjs': `export const messages = ${JSON.stringify(messages)};\n`,
      './worker.mjs': rawWorker,
      './refusal.mjs': await readFile('game/web/refusal.mjs', 'utf8'),
      './wire.mjs': await readFile('game/web/wire.mjs', 'utf8'),
      './record.mjs': await readFile('game/web/record.mjs', 'utf8'),
      './ring/ring.mjs': await readFile('gpu/ring/ring.mjs', 'utf8'),
      './ring/command-reader.mjs': await readFile('gpu/ring/command-reader.mjs', 'utf8'),
      './ring/reply-schema.mjs': await readFile('gpu/ring/reply-schema.mjs', 'utf8'),
      './ring/shared/replies.mjs': await readFile('gpu/web/shared/replies.mjs', 'utf8'),
    };
    const droppedCase = await bundleJs('./worker.mjs', {
      ...rawSources,
      './worker.mjs': rawWorker.replace("case 'barrier': return;", ''),
    });
    assert.throws(
      () => assertDeliveryPreserved(hostCode, droppedCase.main.code, messages, ['open'], workerExports),
      /barrier/,
      'a bundled worker with case barrier removed (table intact) must be refused',
    );
    const renamedField = await bundleJs('./worker.mjs', {
      ...rawSources,
      './worker.mjs': rawWorker.replaceAll('data.n', 'data.steps'),
    });
    assert.throws(
      () => assertDeliveryPreserved(hostCode, renamedField.main.code, messages, ['open'], workerExports),
      /\bn\b/,
      'a bundled worker reading data.n under another name (table intact) must be refused',
    );
    assertMessagesCovered(all);
    assert.throws(
      () => assertMessagesCovered({ ...all, extra: { id: 'integer' } }),
      /every message in messages\.json/,
    );
    assert.throws(
      () => assertMessagesCovered({ ...all, advance: { ...all.advance, extra: 'integer' } }),
      /message advance must check every declared field/,
    );
  });

  test('split bundles with shared live bindings keep bundler names and validate against the emitted chunk graph', async () => {
    for (const [label, sources] of [['direct', splitFixtureDirect], ['shared', splitFixtureShared]]) {
      const split = await bundleJs('./entry.mjs', sources);
      const emitted = split.chunks.map(c => c.file);
      assert(emitted.includes('entry.mjs'), `${label}: entry keeps bundler .mjs name`);
      assert(emitted.includes('sound.mjs'), `${label}: on-demand chunk keeps bundler .mjs name`);
      for (const c of split.chunks) {
        assertMinifiedJs(c.file, c.code, emitted);
      }
      const sound = split.chunks.find(c => c.file === 'sound.mjs');
      assert(!sound.code.includes('.js'), `${label}: emitted reference must not point to .js: ${sound.code}`);
    }
    // A field in an emitted game shape can have the same name as a keyword.
    assertMinifiedJs('entry.mjs', 'export const a=["from",{record:[["x",1]]}];');
    assertMinifiedJs('entry.mjs', 'export const a=()=>import(`./sound.mjs`);', ['entry.mjs', 'sound.mjs']);
    assertMinifiedJs('entry.mjs', 'export const a=require=>require.draw();');
    for (const call of [
      '(e(),self).require(e.path)', '(0,(e(),window).require).call(null,e)', '(e(),globalThis)?.["require"](e)',
      '(0,self.require)(e)', '(0,window?.require)(e)', '(0,require)(e)', 'self.require.call(null,e)', 'window.require["apply"](null,[e])',
      'require(e)', 'globalThis.require(e)', 'self["require"](e)', 'window.require(e)', '(window?.require)(e)', '(self?.["require"])(e)',
    ]) {
      const request = `export const a=e=>${call};`;
      const bundled = await bundleJs('./entry.mjs', { './entry.mjs': request });
      for (const code of [request, bundled.main.code]) {
        assert.throws(() => assertMinifiedJs('entry.mjs', code), /require/);
      }
    }
    const local = await bundleJs('./entry.mjs', { './entry.mjs': 'export const a=(require,e)=>require(e)+e.require();' });
    assertMinifiedJs('entry.mjs', local.main.code);
    for (const [code, missing] of [
      ['export const a=e=>import("external-pkg/"+e);', /computed import/],
      ['export const a=e=>import(`./${e}.mjs`);', /computed import/],
      ['require("external-pkg");', /external-pkg/],
      ['export{a}from"./absent.mjs";', /absent\.mjs/],
      ['import{a}from"./missing.mjs";export{a};', /missing\.mjs/],
      ['import{a}from"../outside.mjs";export{a};', /outside\.mjs/],
      ['import{a}from"external-pkg";export{a};', /external-pkg/],
      ['import{clicks as e}from"./entry.js";export{e};', /entry\.js/],
      ['import"./side.mjs";', /side\.mjs/],
      ['export*from"./other.mjs";', /other\.mjs/],
      ['import(`./later.mjs`);', /later\.mjs/],
    ]) {
      assert.throws(() => assertMinifiedJs('sound.mjs', code, ['entry.mjs', 'sound.mjs']), missing);
    }
  });

  test('folded worker bundles strip dead ring encode_fixture, point only at the page wasm, and refuse an unstripped ring seed', async () => {
    const workerCode = await readFile('game/web/dist/worker.mjs', 'utf8');
    assertWorkerWasmUrl(workerCode, false);
    const checkWorkerCode = await readFile('game/web/dist/check/worker.mjs', 'utf8');
    assertWorkerWasmUrl(checkWorkerCode, true);
    const lfWorkerCode = await readFile('game/fixtures/lantern-field/web/dist/worker.mjs', 'utf8');
    assertWorkerWasmUrl(lfWorkerCode, false);
    const lfCheckWorkerCode = await readFile('game/fixtures/lantern-field/web/dist/check/worker.mjs', 'utf8');
    assertWorkerWasmUrl(lfCheckWorkerCode, true);
    // Seed: bundle worker with unstripped gpu/ring/ring.mjs (both production and check variants) -> refused.
    const messages = JSON.parse(await readFile('game/web/messages.json', 'utf8'));
    const rawWorker = soundGate(await readFile('game/web/worker.mjs', 'utf8'), false);
    const unstrippedSources = {
      './schema.mjs': 'export const input = {}; export const argumentsShape = {}; export const tickRate = 60; export const seed = 1n;\n',
      './protocol.mjs': `export const messages = ${JSON.stringify(messages)};\n`,
      './worker.mjs': rawWorker,
      './refusal.mjs': await readFile('game/web/refusal.mjs', 'utf8'),
      './wire.mjs': await readFile('game/web/wire.mjs', 'utf8'),
      './record.mjs': await readFile('game/web/record.mjs', 'utf8'),
      './ring/ring.mjs': await readFile('gpu/ring/ring.mjs', 'utf8'),
      './ring/command-reader.mjs': await readFile('gpu/ring/command-reader.mjs', 'utf8'),
      './ring/reply-schema.mjs': await readFile('gpu/ring/reply-schema.mjs', 'utf8'),
      './ring/shared/replies.mjs': await readFile('gpu/web/shared/replies.mjs', 'utf8'),
    };
    const unstrippedProd = await bundleJs('./worker.mjs', unstrippedSources);
    assert.throws(() => assertWorkerWasmUrl(unstrippedProd.main.code, false), /encode_fixture/);
    const unstrippedCheck = await bundleJs('./check/worker.mjs', {
      ...unstrippedSources,
      './check/worker.mjs': rawWorker.replaceAll("'./ring/", "'../ring/").replace("'./fixture.wasm'", "options.wasm ? './' + options.wasm : '../fixture.wasm'"),
      './check/schema.mjs': unstrippedSources['./schema.mjs'],
      './check/protocol.mjs': unstrippedSources['./protocol.mjs'],
      './check/refusal.mjs': unstrippedSources['./refusal.mjs'],
      './check/wire.mjs': unstrippedSources['./wire.mjs'],
      './check/record.mjs': unstrippedSources['./record.mjs'],
    });
    assert.throws(() => assertWorkerWasmUrl(unstrippedCheck.main.code, true), /encode_fixture/);
    // Also verify stripRingFixture produces a valid bundle passing assertWorkerWasmUrl.
    const strippedProd = await bundleJs('./worker.mjs', {
      ...unstrippedSources,
      './ring/ring.mjs': stripRingFixture(unstrippedSources['./ring/ring.mjs']),
    });
    assertWorkerWasmUrl(strippedProd.main.code, false);
  });

  test('JavaScript bundling from two distinct checkout working directories is byte-identical and refuses a cwd-dependent seed', async () => {
    const dirA = await mkdtemp(join(tmpdir(), 'exact-checkout-a-'));
    const dirB = await mkdtemp(join(tmpdir(), 'exact-checkout-longer-b-'));
    const filesToCopy = [
      'game/scripts/artifact.mjs',
      'game/scripts/optimizer.mjs',
      'game/web/tests/devices.mjs',
      'package.json',
      'game/web/build.mjs', 'game/web/bun-pin.mjs', 'game/web/bundler-pin.mjs', 'game/web/store.mjs', 'game/web/plain.mjs',
      'game/web/build-ledger.mjs', 'game/web/development-scan.mjs',
      'game/web/pages.mjs', 'game/web/device-seams.mjs', 'game/web/gamepad.mjs',
      'game/dev/content.mjs', 'game/dev/line.mjs', 'game/dev/place.mjs',
      'game/web/head.mjs',
      'game/post/tests/linked.mjs',
      'game/web/host.mjs',
      'game/web/worker.mjs',
      'game/web/os-text.mjs',
      'game/web/refusal.mjs',
      'game/web/wire.mjs',
      'game/web/record.mjs',
      'game/web/messages.json',
      'game/web/index.html',
      'game/fixtures/lantern-field/web/index.html',
      'game/fixtures/lantern-field/web/browser-check.mjs',
      'gpu/ring/ring.mjs',
      'gpu/ring/command-reader.mjs',
      'gpu/ring/reply-schema.mjs',
      'gpu/ring/tests/wasm-bytes.mjs',
      'gpu/web/shared/replies.mjs',
    ];
    // The build reads the workspace's members and their page descriptions as it loads.
    const members = Bun.TOML.parse(await readFile('game/Cargo.toml', 'utf8')).workspace.members;
    filesToCopy.push('game/Cargo.toml', ...members.map(m => `game/${m}/Cargo.toml`), ...Object.values(games).map(g => `${g.dir}/page.mjs`));
    const stage = async root => {
      for (const rel of filesToCopy) {
        await mkdir(dirname(join(root, rel)), { recursive: true });
        await copyFile(rel, join(root, rel));
      }
      await symlink(resolve('node_modules'), join(root, 'node_modules'));
    };
    const bundleInDir = async (cwd, seedCwd = false) => {
      const script = `
        import { readFile } from 'node:fs/promises';
        import { bundleJs, soundGate } from './game/web/build.mjs';
        const messages = JSON.parse(await readFile('game/web/messages.json', 'utf8'));
        const sources = {
          './schema.mjs': 'export const input = {}; export const argumentsShape = {}; export const tickRate = 60; export const seed = 1n;\\n',
          './protocol.mjs': 'export const messages = ' + JSON.stringify(messages) + ';\\n',
          './host.mjs': soundGate(await readFile('game/web/host.mjs', 'utf8'), false),
          './worker.mjs': soundGate(await readFile('game/web/worker.mjs', 'utf8'), false),
          './refusal.mjs': await readFile('game/web/refusal.mjs', 'utf8'),
          './wire.mjs': await readFile('game/web/wire.mjs', 'utf8'),
          './record.mjs': await readFile('game/web/record.mjs', 'utf8'),
          './ring/ring.mjs': await readFile('gpu/ring/ring.mjs', 'utf8'),
          './ring/command-reader.mjs': await readFile('gpu/ring/command-reader.mjs', 'utf8'),
          './ring/reply-schema.mjs': await readFile('gpu/ring/reply-schema.mjs', 'utf8'),
          './ring/shared/replies.mjs': await readFile('gpu/web/shared/replies.mjs', 'utf8'),
          './browser-check.mjs': await readFile('game/fixtures/lantern-field/web/browser-check.mjs', 'utf8'),
        };
        if (${JSON.stringify(seedCwd)}) {
          sources['./host.mjs'] += '\\nexport const checkoutDir = ' + JSON.stringify(process.cwd()) + ';\\n';
        }
        const host = await bundleJs('./host.mjs', sources);
        const worker = await bundleJs('./worker.mjs', sources);
        const lfSources = { ...sources, './host.mjs': sources['./host.mjs'] + "\\nexport { driveTenSeconds } from './browser-check.mjs';\\n" };
        const lfHost = await bundleJs('./host.mjs', lfSources);
        const out = {};
        for (const [prefix, b] of [['drift/', host], ['drift/', worker], ['lf/', lfHost]]) {
          for (const c of b.chunks) out[prefix + c.file] = c.code;
        }
        console.log(JSON.stringify(out));
      `;
      const child = Bun.spawn([process.execPath, '-e', script], { cwd, stdout: 'pipe', stderr: 'pipe' });
      const [code, out, err] = await Promise.all([child.exited, new Response(child.stdout).text(), new Response(child.stderr).text()]);
      assert.equal(code, 0, `bundle in ${cwd} failed:\n${err}`);
      return JSON.parse(out);
    };
    const compare = (a, b) => {
      assert.deepEqual(Object.keys(a).sort(), Object.keys(b).sort(), 'emitted module set differs between checkout directories');
      for (const file of Object.keys(a)) {
        assert.equal(Buffer.compare(Buffer.from(a[file]), Buffer.from(b[file])), 0, `${file} differs between checkout directories`);
      }
    };
    try {
      await Promise.all([stage(dirA), stage(dirB)]);
      compare(await bundleInDir(dirA, false), await bundleInDir(dirB, false));
      const seededA = await bundleInDir(dirA, true);
      const seededB = await bundleInDir(dirB, true);
      assert.throws(() => compare(seededA, seededB), /differs between checkout directories/);
    } finally {
      await Promise.all([rm(dirA, { recursive: true, force: true }), rm(dirB, { recursive: true, force: true })]);
    }
  });

  test('delivery report check requires complete nightly and stable groups and refuses subset-only stable reports', () => {
    const fullGroup = panic => ({
      checks: ['refusals', 'receipt-overflow', 'messages', 'split', 'picture', 'repeat', 'input', 'rest', 'backlog', 'resize', 'loss', 'panic', 'save', 'durable-store'],
      fixes: [{ name: 'encoder-surface', status: 'PASS' }],
      round: [{ name: 'panic-message', status: 'PASS' }],
      visibility: { hidden: true, milliseconds: 3000, ticks: 0 },
      panic,
    });
    const good = { ...fullGroup('E0003: the game stopped'), stable: fullGroup('E0001: game panicked') };
    assertDeliveryReportComplete(good);
    assert.throws(
      () => assertDeliveryReportComplete({ ...good, stable: { refusals: {}, panic: 'E0001: game panicked' } }),
      /stable delivery missing acceptance check/,
    );
    assert.throws(
      () => assertDeliveryReportComplete({ ...good, stable: fullGroup('E0003: the game stopped') }),
      /stable delivery panic expectation mismatch/,
    );
  });

  for (const store of [false, true]) test(`two ${store ? 'store' : 'ordinary'} check builds are byte-identical and carry their own modules`, async () => {
    const flags = ['--game', 'drift', '--check', ...(store ? ['--store'] : [])];
    const a = await runBuild(flags);
    const b = await runBuild(flags, true);
    try {
      assert.equal(a.code, 0, `build A failed:\n${a.err}`);
      assert.equal(b.code, 0, `build B failed:\n${b.err}`);
      assert.notEqual(a.dir, b.dir);
      const tableA = JSON.parse(await readFile(join(a.dir, 'bytes.json'), 'utf8'));
      const tableB = JSON.parse(await readFile(join(b.dir, 'bytes.json'), 'utf8'));
      const files = ['fixture.wasm', 'index.html', 'host.mjs', ...(store ? ['store.mjs'] : []), 'worker.mjs'];
      const accepts = table => assert.deepEqual(table.files.map(f => f.file), files);
      accepts(tableA);
      accepts(tableB);
      assert.equal(await Bun.file(join(b.dir, 'store.mjs')).exists(), store, 'an ordinary build removes a stale store chunk');
      // The seed: a store chunk leaks into an ordinary page, or is missing from a store page.
      const seededFiles = store ? tableA.files.filter(f => f.file !== 'store.mjs') : [...tableA.files, { file: 'store.mjs' }];
      assert.throws(() => accepts({ ...tableA, files: seededFiles }));
      assert.equal(tableA.ceiling, CEILING + (store ? 2 * 1024 : 0));
      for (const file of [...files, 'refusals.json', 'names.json']) {
        const bytesA = await readFile(join(a.dir, file));
        const bytesB = await readFile(join(b.dir, file));
        assert.equal(Buffer.compare(bytesA, bytesB), 0, `${file} differs between two build directories`);
      }
      assert(tableA.sourceModules?.['host.mjs']?.length >= 3, 'host bundle attributes source modules');
      assert(tableA.sourceModules?.['worker.mjs']?.length >= 10, 'worker bundle attributes source modules');
      assert(tableA.sourceModules['worker.mjs'].some(r => r.file === 'ring/ring.mjs'), 'ring.mjs attributed');
      assert(!tableA.sourceModules['worker.mjs'].some(r => r.file === 'frames.mjs'));
      for (const file of ['host.mjs', 'worker.mjs']) {
        assert.doesNotMatch(await readFile(join(a.dir, file), 'utf8'), /watchFrames|frameStats/);
      }
      for (const rows of Object.values(tableA.sourceModules)) {
        const sum = rows.reduce((n, r) => n + r.share, 0);
        assert(Math.abs(sum - 1) < 0.01, `shares sum near 1, got ${sum}`);
      }
      const attr = sourceAttribution([{ file: 'a.mjs', modules: ['./x.mjs', './y.mjs'] }], { './x.mjs': '1234', './y.mjs': '5678' });
      assert.deepEqual(attr['a.mjs'].map(r => r.share), [0.5, 0.5]);
    } finally {
      await rm(a.dir, { recursive: true, force: true });
      await rm(b.dir, { recursive: true, force: true });
    }
  }, 120_000);

  test('an opt-in delivery and its check copy expose the rate without development commands or pass timings', async () => {
    const dir = await mkdtemp(join(tmpdir(), 'game-frame-rate-'));
    try {
      const page = await readFile('game/web/fixture/page.mjs', 'utf8');
      await writeFile(join(dir, 'page.mjs'), page.replace('export default {', 'export default { frameRate: true,'));
      for (const file of ['Cargo.toml', 'index.html']) await copyFile(join('game/web/fixture', file), join(dir, file));
      const built = await runBuild(['--game', dir, '--check'], false, join(dir, 'dist'));
      assert.equal(built.code, 0, built.err);
      const table = JSON.parse(await readFile(join(built.dir, 'bytes.json'), 'utf8'));
      assert(table.sourceModules['worker.mjs'].some(r => r.file === 'frames.mjs'));
      for (const file of ['host.mjs', 'worker.mjs', 'check/host.mjs', 'check/worker.mjs']) {
        const code = await readFile(join(built.dir, file), 'utf8');
        assert.match(code, /watchFrames/);
        assert.match(code, /frameStats/);
        assert.doesNotMatch(code, /\bdevelopment\b|gpuFrames|intervals|timestamp-query/);
      }
    } finally {
      await rm(dir, { recursive: true, force: true });
    }
  }, 120_000);

  test('development build ships unbundled source modules and refuses a seeded bundled list', async () => {
    assert.throws(() => assertUnbundledDev(['fixture.wasm', 'index.html', 'host.mjs', 'worker.mjs'], ['host.mjs', 'ring/ring.mjs']), /must stay unbundled; missing: ring\/ring\.mjs/);
    const dev = await runBuild(['--game', 'drift', '--development']);
    try {
      assert.equal(dev.code, 0, `dev build failed:\n${dev.err}`);
      const table = JSON.parse(await readFile(join(dev.dir, 'bytes.json'), 'utf8'));
      assert(table.files.some(f => f.file === 'ring/ring.mjs'), 'development ships ring/ring.mjs');
      assert(table.files.some(f => f.file === 'wire.mjs'), 'development ships wire.mjs');
      const sources = { './host.mjs': await readFile('game/web/host.mjs', 'utf8'), './worker.mjs': await readFile('game/web/worker.mjs', 'utf8') };
      pageSeams(sources, { ...await selectGame(['--game', 'drift']), frameRate: true });
      sources['./host.mjs'] = sources['./host.mjs'].replace('    firstFrame:', "    development: (topic, bytes) => request('development', { topic, bytes: [...bytes] }),\n    firstFrame:");
      assert.equal(await readFile(join(dev.dir, 'host.mjs'), 'utf8'), marked(soundGate(sources['./host.mjs'].replace('/* BRIDGE_IMPORTS */', ''), false)));
      const ring = (await readFile('gpu/ring/ring.mjs', 'utf8'))
        .replaceAll('EXACT_GPU_TIMESTAMPS', 'true')
        .replace(/\/\* WARMUP \*\/.*?\/\* WARMUP_END \*\/\s*/gs, '');
      assert.equal(await readFile(join(dev.dir, 'ring/ring.mjs'), 'utf8'), ring);
    } finally {
      await rm(dev.dir, { recursive: true, force: true });
    }
  }, 120_000);
});

test('a game that registers sound and exports no sound hook is refused, naming the line to add', () => {
  assert.equal(assertHeard('silent', { '0x1': 'Drifter' }, ['make']), false);
  assert.equal(assertHeard('heard', { '0x1': AUDIO_LIST }, ['make', 'sound_new']), true);
  // The seed: a game that registers sound and whose `exact_game_web_sound::export!` is missing.
  assert.throws(() => assertHeard('unhooked', { '0x1': AUDIO_LIST }, ['make']), /unhooked registers sound .* fix: add exact_game_web_sound::export!/);
});

test('a delivery mixer carries no audio refusal sentence: its page reads the sidecar', async () => {
  const mixer = await readFile('game/web/sounding/dist/mixer.wasm');
  assertNoRefusalSentences(mixer);
  // The seed: a mixer that kept its sentences.
  assert.throws(() => assertNoRefusalSentences(Buffer.concat([mixer, Buffer.from('past 7: a batch is missing')])), /audio batch refusal/);
});

test('a delivery holds no check-only export or message: a test\'s rollback is a check build\'s', () => {
  assertNoCheckOnly(['make', 'sound_new'], 'case"sound":');
  assert.throws(() => assertNoCheckOnly(['make', 'sound_hold'], ''), /holds what a check build alone may: sound_hold/);
  assert.throws(() => assertNoCheckOnly(['make'], `{sound:{id:"integer"},rollback:{id:"integer"}}`), /rollback/);
  assert.throws(() => assertNoCheckOnly(['make'], `e.sound_confirm(t)`), /sound_confirm/);
  assert.throws(() => assertNoCheckOnly(['make', 'exact_scenario_drive'], ''), /exact_scenario_drive/);
  assert.throws(() => assertNoCheckOnly(['make', 'drift_hash'], ''), /drift_hash/);
});

test('a delivery holds no export of the proof, by whatever name the proof gives one', async () => {
  // The hooks `export!` expands in the proof's build, read from the macro that writes them.
  const hooks = [...(await readFile('game/scenario/src/wasm.rs', 'utf8')).matchAll(/pub extern "C" fn (\w+)\(/g)].map(match => match[1]);
  assert(hooks.length >= 7 && hooks.includes('exact_scenario_drive_buffer') && hooks.every(name => name.startsWith('exact_scenario_')), hooks.join(', '));
  for (const name of [...hooks, 'exact_scenario_drive_alloc', 'exact_scenario_a_hook_not_yet_written']) {
    assert.throws(() => assertNoCheckOnly(['make', name], ''), new RegExp(`: a delivery holds what a check build alone may: ${name}; fix: export test and architecture hooks only in their check builds\n`), name);
    assert.throws(() => assertNoCheckOnly(['make'], `e.${name}(b)`), /holds what a check build alone may: the proof's exact_scenario_ exports/, name);
  }
  assertNoCheckOnly(['make', 'scenario_new', 'exact_game_start'], 'e.scenario()');
});

test('a delivery holds none of the start\'s timing marks, which its check and development pages keep', async () => {
  const source = soundGate(await readFile('game/web/worker.mjs', 'utf8'), false);
  const sources = { './worker.mjs': source, './schema.mjs': 'export const input = {}, argumentsShape = {}, tickRate = 60, seed = 0n;', './protocol.mjs': 'export const messages = {};' };
  for (const name of ['refusal.mjs', 'wire.mjs', 'record.mjs']) sources[`./${name}`] = await readFile(`game/web/${name}`, 'utf8');
  for (const [name, path] of [['ring/ring.mjs', 'gpu/ring/ring.mjs'], ['ring/command-reader.mjs', 'gpu/ring/command-reader.mjs'], ['ring/reply-schema.mjs', 'gpu/ring/reply-schema.mjs'], ['ring/shared/replies.mjs', 'gpu/web/shared/replies.mjs']]) sources[`./${name}`] = await readFile(path, 'utf8');
  const delivered = (await bundleJs('./worker.mjs', sources)).main.code, checked = (await bundleJs('./worker.mjs', sources, { marks: true })).main.code;
  assertNoCheckOnly([], delivered);
  assert.match(checked, /performance\.mark\(`start\.compiled`\)/);
  // The seed: a delivery bundled with the marks kept.
  assert.throws(() => assertNoCheckOnly([], checked), /timing marks/);
});

test('a page\'s HTML starts its worker and its host module\'s fetch as it is parsed', () => {
  const html = '<!doctype html>\n<html lang="en"><meta charset="utf-8">\n<title>t</title><script type="module">import { open } from \'./host.mjs\';</script></html>';
  const early = startEarly(html), head = early.indexOf('<script data-worker>');
  assert(head > early.indexOf('<meta charset="utf-8">') && head < early.indexOf('<title>') && early.includes('<link rel="modulepreload" href="./host.mjs">'));
  assert.match(early, /u=new URL\('\.\/worker\.mjs',document\.baseURI\)\.href,w=s\.worker=new Worker\(u,\{type:'module'\}\);w\.url=u;/);
  assert.match(early, /e\.preventDefault\(\);w\.failed=e/, 'an early error is kept for open, which alone reports it');
  assert.throws(() => startEarly('<!doctype html><title>t</title>'), /no <meta charset="utf-8">/);
  // After the last base and policy of the head, which govern it as they do the page's own scripts; none in the body counts.
  const policy = '<meta http-equiv="Content-Security-Policy" content="script-src \'self\'">';
  for (const head of ['<base href="../">', policy, `${policy}<base href="/x/">`, `<base href="/x/"><meta name="viewport" content="width=1">${policy.toLowerCase()}`]) {
    const built = startEarly(`<!doctype html><html><meta charset="utf-8">${head}<title>t</title></html>`);
    assert.equal(built.indexOf('<link rel="modulepreload"'), built.indexOf(head) + head.length, `the head follows ${head}`);
  }
  const bodied = startEarly(`<!doctype html><html><head><meta charset="utf-8"></head><body><base href="/y/"></body></html>`);
  assert(bodied.indexOf('<link rel="modulepreload"') < bodied.indexOf('</head>'), 'a base in the body does not move it');
});
