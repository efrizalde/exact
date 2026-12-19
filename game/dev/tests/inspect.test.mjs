// Unit, W1 seeded, and end-to-end seam checks for `./game inspect` (`game/dev/inspect.mjs`).
import { afterAll, test } from 'bun:test';
import assert from 'node:assert/strict';
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, extname, join } from 'node:path';
import { deflateSync } from 'node:zlib';
import { analyzeImage, binaryName, decodePng, formatReport, heldRefusal, inspect, parseInspectArgs, verifyLookReport } from '../inspect.mjs';
import { Refusal } from '../line.mjs';
import { ENGINE, scratch } from './games.mjs';

const root = scratch('inspect');
afterAll(root.remove);

function crc32(bytes) {
  let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i++) {
    c ^= bytes[i];
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
  }
  return (~c) >>> 0;
}

function pngChunk(type, data) {
  const out = new Uint8Array(12 + data.length);
  const dv = new DataView(out.buffer);
  dv.setUint32(0, data.length, false);
  for (let i = 0; i < 4; i++) out[4 + i] = type.charCodeAt(i);
  out.set(data, 8);
  dv.setUint32(8 + data.length, crc32(out.subarray(4, 8 + data.length)), false);
  return out;
}

function paethRef(a, b, c) {
  const p = a + b - c;
  const pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
  return pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
}

/** Encodes RGBA or RGB pixels into a PNG using the requested per-row filter and optional deflate compression. */
function encodePng(pixels, width, height, { colorType = 6, filter = 0, stored = false } = {}) {
  const bpp = colorType === 6 ? 4 : 3;
  const stride = width * bpp;
  const raw = new Uint8Array(height * (stride + 1));
  for (let y = 0; y < height; y++) {
    const f = Array.isArray(filter) ? filter[y % filter.length] : filter;
    raw[y * (stride + 1)] = f;
    for (let x = 0; x < stride; x++) {
      const cur = pixels[y * stride + x];
      const a = x >= bpp ? pixels[y * stride + x - bpp] : 0;
      const b = y > 0 ? pixels[(y - 1) * stride + x] : 0;
      const c = x >= bpp && y > 0 ? pixels[(y - 1) * stride + x - bpp] : 0;
      let enc;
      if (f === 0) enc = cur;
      else if (f === 1) enc = (cur - a) & 0xff;
      else if (f === 2) enc = (cur - b) & 0xff;
      else if (f === 3) enc = (cur - ((a + b) >> 1)) & 0xff;
      else enc = (cur - paethRef(a, b, c)) & 0xff;
      raw[y * (stride + 1) + 1 + x] = enc;
    }
  }
  let zlib;
  if (stored) {
    // Matches `game/native/src/held.rs::png` stored zlib blocks.
    const out = [0x78, 0x01];
    for (let off = 0; off < raw.length; off += 65535) {
      const end = Math.min(raw.length, off + 65535);
      const len = end - off;
      out.push(end === raw.length ? 1 : 0);
      out.push(len & 0xff, (len >> 8) & 0xff, (~len) & 0xff, ((~len) >> 8) & 0xff);
      for (let i = off; i < end; i++) out.push(raw[i]);
    }
    let a = 1, b = 0;
    for (let i = 0; i < raw.length; i++) { a = (a + raw[i]) % 65521; b = (b + a) % 65521; }
    const adler = ((b << 16) | a) >>> 0;
    out.push((adler >>> 24) & 0xff, (adler >>> 16) & 0xff, (adler >>> 8) & 0xff, adler & 0xff);
    zlib = new Uint8Array(out);
  } else {
    zlib = new Uint8Array(deflateSync(raw));
  }
  const ihdr = new Uint8Array(13);
  const dv = new DataView(ihdr.buffer);
  dv.setUint32(0, width, false);
  dv.setUint32(4, height, false);
  ihdr[8] = 8;
  ihdr[9] = colorType;
  const sig = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);
  const chunks = [sig, pngChunk('IHDR', ihdr), pngChunk('IDAT', zlib), pngChunk('IEND', new Uint8Array(0))];
  const total = chunks.reduce((s, ch) => s + ch.length, 0);
  const png = new Uint8Array(total);
  let at = 0;
  for (const ch of chunks) { png.set(ch, at); at += ch.length; }
  return png;
}

function makeRichRgba(width, height, shift = 0) {
  const rgba = new Uint8Array(width * height * 4);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const o = (y * width + x) * 4;
      rgba[o] = (20 + Math.floor((x * 200) / width) + shift) & 0xff;
      rgba[o + 1] = (40 + Math.floor((y * 160) / height)) & 0xff;
      rgba[o + 2] = (70 + Math.floor(((x + y) * 90) / (width + height))) & 0xff;
      rgba[o + 3] = 255;
    }
  }
  return rgba;
}

test('decodePng round-trips stored blocks, deflate, RGB/RGBA, and all five PNG filters', () => {
  const w = 13, h = 10;
  const rgba = makeRichRgba(w, h);
  const storedPng = encodePng(rgba, w, h, { stored: true, filter: 0 });
  const decStored = decodePng(storedPng);
  assert.equal(decStored.width, w);
  assert.equal(decStored.height, h);
  assert.deepEqual(decStored.rgba, rgba);

  const filteredPng = encodePng(rgba, w, h, { stored: false, filter: [0, 1, 2, 3, 4] });
  assert.deepEqual(decodePng(filteredPng).rgba, rgba);

  const rgb = new Uint8Array(w * h * 3);
  for (let i = 0; i < w * h; i++) {
    rgb[i * 3] = rgba[i * 4];
    rgb[i * 3 + 1] = rgba[i * 4 + 1];
    rgb[i * 3 + 2] = rgba[i * 4 + 2];
  }
  const rgbPng = encodePng(rgb, w, h, { colorType: 2, filter: 4 });
  assert.deepEqual(decodePng(rgbPng).rgba, rgba);

  assert.throws(() => decodePng(new Uint8Array([1, 2, 3, 4])), /not a valid PNG/);
  assert.throws(() => decodePng(storedPng.subarray(0, 25)), /not a valid PNG|truncated/);
});

test('analyzeImage computes objective metrics and flags unambiguous visual failures', () => {
  const w = 16, h = 16;
  const rich1 = makeRichRgba(w, h, 0);
  const rich2 = makeRichRgba(w, h, 24);
  const ok1 = analyzeImage(rich1, w, h);
  assert.deepEqual(ok1.warnings, []);
  assert(ok1.contrast > 80 && ok1.dominant_color_pct < 25 && ok1.mean_saturation > 0.2);

  // Idle identical frame without --input does NOT trigger a false warning.
  const idle = analyzeImage(rich1, w, h, { prevRgba: rich1, hadInput: false });
  assert.equal(idle.changed_pct, 0);
  assert.deepEqual(idle.warnings, []);

  // Identical frame WITH --input flags input_had_no_effect.
  const stuck = analyzeImage(rich1, w, h, { prevRgba: rich1, hadInput: true });
  assert.deepEqual(stuck.warnings, ['input_had_no_effect']);

  // Changed frame WITH --input clears warnings and reports exact delta.
  const moved = analyzeImage(rich2, w, h, { prevRgba: rich1, hadInput: true });
  assert.deepEqual(moved.warnings, []);
  assert(moved.changed_pct > 95);

  // Pitch-black render flags both blank_or_uniform and too_dark.
  const black = new Uint8Array(w * h * 4);
  for (let i = 3; i < black.length; i += 4) black[i] = 255;
  const darkStats = analyzeImage(black, w, h);
  assert(darkStats.warnings.includes('too_dark'));
  assert(darkStats.warnings.includes('blank_or_uniform'));
  assert.equal(darkStats.crushed_black_pct, 100);

  // Flat mid-gray flags blank_or_uniform only.
  const flat = new Uint8Array(w * h * 4).fill(128);
  for (let i = 3; i < flat.length; i += 4) flat[i] = 255;
  assert.deepEqual(analyzeImage(flat, w, h).warnings, ['blank_or_uniform']);

  // Overexposed half-white frame flags clipped_exposure.
  const blown = makeRichRgba(w, h);
  for (let i = 0; i < (w * h) / 2; i++) {
    blown[i * 4] = blown[i * 4 + 1] = blown[i * 4 + 2] = 255;
  }
  const clippedStats = analyzeImage(blown, w, h);
  assert(clippedStats.warnings.includes('clipped_exposure'));
  assert.equal(clippedStats.clipped_white_pct, 50);

  // W1 seeded check: removing the clipped_exposure detector would miss a blown-out frame.
  const brokenAnalyze = (rgba) => {
    const m = analyzeImage(rgba, w, h);
    return { ...m, warnings: m.warnings.filter(x => x !== 'clipped_exposure') };
  };
  assert(!brokenAnalyze(blown).warnings.includes('clipped_exposure'));
});

test('parseInspectArgs resolves defaults, scripts, explicit shots, and refuses malformed options', () => {
  const dir = join(root.dir, 'parse-game');
  mkdirSync(join(dir, 'inspect'), { recursive: true });
  const orbit = join(dir, 'inspect', 'orbit.script');
  writeFileSync(orbit, '1 key KeyD down\n10 key KeyD up\n');

  // Defaults discover `inspect/*.script`.
  const def = parseInspectArgs([], dir);
  assert.deepEqual(def.shots, [
    { name: 'start', ticks: 1, input: null },
    { name: 'settled', ticks: 45, input: null },
    { name: 'orbit', ticks: 45, input: orbit },
  ]);
  assert.equal(def.out, join(dir, 'target', 'inspect'));

  // Explicit --ticks and --input skip auto-discovered inspect/*.script.
  const custom = parseInspectArgs(['--ticks', '5,90', '--input', 'inspect/orbit.script', '--size', '640x360', '--scale', '2', '--json'], dir);
  assert.deepEqual(custom.shots, [
    { name: 't5', ticks: 5, input: null },
    { name: 't90', ticks: 90, input: orbit },
  ]);
  assert.equal(custom.size, '640x360');
  assert.equal(custom.scale, '2');
  assert.equal(custom.json, true);

  // Repeatable --shot overrides --ticks.
  const shots = parseInspectArgs(['--shot', 'hero:30', '--shot', 'turned:60:inspect/orbit.script'], dir);
  assert.deepEqual(shots.shots, [
    { name: 'hero', ticks: 30, input: null },
    { name: 'turned', ticks: 60, input: orbit },
  ]);

  // Refusals always name a fix.
  for (const bad of [
    ['--nope'],
    ['--ticks', 'abc'],
    ['--size', 'not-a-size'],
    ['--scale', '0'],
    ['--input', 'missing.script'],
    ['--shot', 'bad/name:10'],
    ['--shot', 'onlyname'],
    ['--report', '--shot', 'hero:1', '--shot', 'hero:45'],
    ['--report', '--shot', 'hero:1', '--shot', 'Hero:45'],
    ['--ticks', '1,01'],
  ]) {
    assert.throws(() => parseInspectArgs(bad, dir), err => err instanceof Refusal && /; fix: \S/.test(err.message), bad.join(' '));
  }
});

function fakeBuild(game, name) {
  const executable = join(game.dir, name + '.exe');
  writeFileSync(executable, 'first build');
  return executable;
}

test('inspect builds once, captures multiple shots, writes report.json, and refuses missing binary or PNG', async () => {
  const dir = join(root.dir, 'run-game');
  mkdirSync(join(dir, 'src'), { recursive: true });
  writeFileSync(join(dir, 'src', 'main.rs'), 'fn main() {}\n');
  const scriptPath = join(dir, 'move.script');
  writeFileSync(scriptPath, '1 key Space down\n');

  const game = { dir, name: 'demo-game', own: false, manifest: { package: { name: 'demo-game' } } };
  assert.equal(binaryName(game), 'demo-game');

  const built = join(dir, 'demo-game.exe');
  const builds = [], calls = [], printed = [];
  const report = await inspect(
    game,
    ['--shot', 'hero:1', '--shot', 'moved:45:move.script', '--size', '320x180'],
    {
      buildBin: async (_g, binName) => {
        builds.push(binName);
        return fakeBuild(game, binName);
      },
      runShot: async (exe, args) => {
        assert.equal(readFileSync(exe, 'utf8'), 'first build');
        if (!calls.length) writeFileSync(built, 'concurrent build');
        calls.push([exe, ...args]);
        const outPng = args[args.indexOf('--screenshot') + 1];
        const shift = args.includes('--input') ? 32 : 0;
        writeFileSync(outPng, encodePng(makeRichRgba(16, 12, shift), 16, 12, { stored: true }));
        return { hash: shift ? '0123456789abcdef' : 'fedcba9876543210' };
      },
      print: line => printed.push(line),
    },
  );

  assert.deepEqual(builds, ['demo-game'], 'native binary builds exactly once across all shots');
  assert.equal(calls.length, 2);
  assert.equal(calls[0][0], calls[1][0]);
  assert.equal(dirname(calls[0][0]), dir);
  assert.equal(extname(calls[0][0]), '.exe');
  assert(!existsSync(calls[0][0]));
  assert.equal(readFileSync(built, 'utf8'), 'concurrent build');
  assert(calls[0].includes('--held') && calls[0].includes('--size') && calls[0].includes('320x180'));
  assert(calls[1].includes('--input') && calls[1].includes(scriptPath));
  assert.equal(report.shots.length, 2);
  assert(!calls[0].includes('--report') && !('render_workload' in report.shots[0]));
  assert.equal(report.shots[0].metrics.changed_pct, null);
  assert(report.shots[1].metrics.changed_pct > 90);
  assert.deepEqual(report.shots[1].metrics.warnings, []);
  assert(existsSync(report.reportPath));
  const onDisk = JSON.parse(readFileSync(report.reportPath, 'utf8'));
  assert.equal(onDisk.shots[1].hash, '0123456789abcdef');
  assert.match(printed[0], /inspect: demo-game \(2 shots/);
  assert.match(formatReport(report, dir), /moved \(t=45\):.*delta=/);

  // Refuses when no native binary is present.
  const libOnly = { dir: join(root.dir, 'lib-only'), name: 'lib-only', own: false, manifest: {} };
  mkdirSync(libOnly.dir, { recursive: true });
  assert.throws(() => binaryName(libOnly), err => err instanceof Refusal && /no native binary/.test(err.message));

  // Refuses when a shot succeeds without producing its PNG.
  let failed;
  await assert.rejects(
    inspect(game, ['--ticks', '1,2'], {
      buildBin: fakeBuild,
      runShot: async exe => { failed = exe; return { hash: null }; },
      print: () => {},
    }),
    err => err instanceof Refusal && /wrote no PNG/.test(err.message),
  );
  assert(!existsSync(failed));
});

test('grouped inspection clears stale shots and refuses a missing build before either input starts', async () => {
  const dir = join(root.dir, 'vanished');
  const out = join(dir, 'out');
  mkdirSync(out, { recursive: true });
  writeFileSync(join(dir, 'move.script'), '1 key Space down\n');
  writeFileSync(join(out, 'start.png'), 'stale');
  const args = ['--bin', 'demo', '--grouped', '--input', 'move.script', '--out', out];
  await assert.rejects(inspect({ dir, own: false }, args, {
    buildBin: () => join(dir, 'demo'),
    runShot: () => assert.fail('launched without a private copy'),
  }), err => err instanceof Refusal && /demo.*ENOENT.*; fix: \S/.test(err.message));
  assert.deepEqual(readdirSync(out), []);
});

const workload = { render_passes: 3, draws: 7, direct_indices: 90, direct_vertices: 12, indirect_draws: 2 };

/** Exact `game/native/src/held.rs::json` payload shape. */
function makeHeldJson({
  tick = 1,
  hash = '0123456789abcdef',
  pixels = [16, 12],
  phase = 1,
  view_id = 0,
  seen = [
    { producer: 'solids', owner: 'entity:0:1', part: 0, screen_bounds: [2, 2, 10, 10], on_screen: true },
    { producer: 'sprites', owner: 'instance:4294967295:4294967295:hud', part: 0, screen_bounds: [-20, -20, -5, -5], on_screen: false },
  ],
  total_entries = seen.length,
  truncated = false,
  capacities,
  rejections,
  render_workload = workload,
} = {}) {
  return JSON.stringify({
    tick,
    hash,
    pixels,
    phase,
    view_id,
    total_entries,
    truncated,
    capacities,
    rejections,
    render_workload,
    seen,
    frames: [{ tick, phase, digest: 'aaaaaaaaaaaaaaaa' }],
    colours: [{ rgba: [20, 40, 70, 255], drawn: pixels[0] * pixels[1] }],
    records: seen.map(s => ({ rect: s.screen_bounds, rgba: [255, 255, 255, 255], depth: 0.5 })),
  });
}

test('grouped inspection takes one ordered pass per input and compares shots in request order', async () => {
  const dir = join(root.dir, 'groups');
  mkdirSync(dir);
  for (const file of ['left', 'right']) writeFileSync(join(dir, file), '0 draw 0.5\n');
  const game = { dir, name: 'series', own: false };
  const calls = [];
  const seams = {
    print: () => {},
    buildBin: fakeBuild,
    runShot: async (_exe, args) => {
      const value = flag => args.includes(flag) ? args[args.indexOf(flag) + 1] : null;
      const earlier = (value('--capture-at') ?? value('--ticks')).split(',').map(Number);
      const last = earlier.pop();
      assert.notEqual(args.includes('--ticks'), args.includes('--capture-at'));
      const input = value('--input');
      calls.push([input, earlier, last]);
      assert.equal(value('--size'), '8x6');
      assert.equal(value('--scale'), '2');
      const draw = (tick, suffix) => {
        const shift = tick + (input === join(dir, 'left') ? 32 : input ? 64 : 0);
        const hash = shift.toString(16).padStart(16, '0');
        writeFileSync(value('--screenshot') + suffix, encodePng(makeRichRgba(16, 12, shift), 16, 12));
        if (value('--report')) writeFileSync(value('--report') + suffix, makeHeldJson({
          tick, hash, render_workload: { ...workload, direct_vertices: shift },
          capacities: tick === 12 ? [{ producer: 'solids', code: 'A-animate-capacity', used: 3, peak: 3, capacity: 3, refused: 1 }] : [],
          rejections: tick === 21 ? [{ producer: 'other', code: 'B-limit', count: 2 }] : [],
        }));
        return hash;
      };
      const tags = earlier.map(t => 'exact-inspect ' + t + ' ' + draw(t, '.' + t));
      const hash = draw(last, '');
      return { hash, stdout: ['capture enabled', ...tags, hash, 'abcdabcdabcdabcd'].join('\n') };
    },
  };
  const flags = ['--bin', 'series', '--size', '8x6', '--scale', '2'];
  const shots = ['late:21:left', 'other:2:right', 'zero:0', 'early:2:./left', 'copy:2:left',
    'middle:12:left', 'next:25:right', 'second:6', 'again:21:left'];
  const args = [...flags, '--report', ...shots.flatMap(s => ['--shot', s])];
  const fresh = await inspect(game, args, seams);
  const read = shot => [readFileSync(shot.png), readFileSync(shot.look_report.path)];
  const files = fresh.shots.map(read);
  assert.equal(calls.length, shots.length);
  calls.length = 0;
  const grouped = await inspect(game, [...args, '--grouped'], seams);
  assert.deepEqual(calls, [[join(dir, 'left'), [2, 12], 21], [join(dir, 'right'), [2], 25], [null, [0], 6]]);
  assert.deepEqual(grouped, fresh);
  assert.deepEqual(grouped.shots.map(read), files);
  assert.equal(grouped.shots[4].metrics.changed_pixels, 0);
  assert(grouped.shots[4].metrics.warnings.includes('input_had_no_effect'));
  const warned = code => grouped.shots.filter(s => s.metrics.warnings.includes(code)).map(s => s.name);
  assert.deepEqual(warned('A-animate-capacity'), ['middle']);
  assert.deepEqual(warned('B-limit'), ['late', 'again']);
  assert.deepEqual(JSON.parse(readFileSync(grouped.reportPath, 'utf8')), fresh);
  calls.length = 0;
  const same = await inspect(game, [...flags, '--grouped', '--shot', 'first:0', '--shot', 'second:0'], seams);
  assert.deepEqual(calls, [[null, [], 0]]);
  writeFileSync(same.shots[0].png, 'edited');
  assert.deepEqual(decodePng(readFileSync(same.shots[1].png)).rgba, makeRichRgba(16, 12));
  for (const count of [2, 16]) {
    calls.length = 0;
    const ticks = Array.from({ length: count }, (_, i) => count - i);
    const run = await inspect(game, [...flags, '--grouped', '--ticks', '0,' + ticks.join(','), '--input', 'left'], seams);
    assert.deepEqual(calls, [[null, [], 0], [join(dir, 'left'), ticks.slice(1).reverse(), count]]);
    assert.deepEqual(run.shots.map(s => s.ticks), [0, ...ticks]);
    assert(run.shots.every(s => s.hash && !s.look_report && existsSync(s.png)));
  }
});

test('grouped inspection discards failed captures, stale files and ambiguous hash output', async () => {
  const dir = join(root.dir, 'bad-group');
  const out = join(dir, 'out');
  mkdirSync(out, { recursive: true });
  const args = ['--grouped', '--bin', 'series', '--shot', 'late:45', '--shot', 'early:1', '--report', '--out', out];
  const hash = '0123456789abcdef';
  const tag = 'exact-inspect 1 ' + hash;
  const png = encodePng(makeRichRgba(16, 12), 16, 12);
  for (const [seed, pattern] of [
    ['missing', /hash/], ['duplicate', /hash/], ['wrong tick', /hash/], ['malformed', /hash/],
    ['final', /hash/], ['damaged', /early.*PNG/], ['png', /wrote no PNG/], ['json', /wrote no report/],
    ['stale', /disagrees/], ['refused', /past the run's end/],
  ]) {
    for (const name of ['early.png', 'late.png', 'early.report.json', 'late.report.json', 'report.json']) {
      writeFileSync(join(out, name), name.endsWith('.png') ? png : makeHeldJson());
    }
    await assert.rejects(inspect({ dir, name: 'series', own: false }, args, {
      print: () => assert.fail('published a failed capture'),
      buildBin: async () => '/fake/series',
      runShot: async (_exe, argv) => {
        assert(!existsSync(join(out, 'early.png')) && !existsSync(join(out, 'late.report.json')));
        const path = argv[argv.indexOf('--screenshot') + 1];
        const json = argv[argv.indexOf('--report') + 1];
        writeFileSync(path, png);
        writeFileSync(json, makeHeldJson({ tick: 45 }));
        if (seed !== 'png') writeFileSync(path + '.1', seed === 'damaged' ? 'partial' : png);
        if (seed !== 'json') writeFileSync(json + '.1', makeHeldJson({ hash: seed === 'stale' ? 'abcdabcdabcdabcd' : hash }));
        if (seed === 'refused') throw new Refusal("script tick 2 is past the run's end at 1", 'raise --ticks');
        const tags = { missing: '', duplicate: tag + '\n' + tag, 'wrong tick': 'exact-inspect 2 ' + hash, malformed: 'exact-inspect 1 x' };
        return { hash: seed === 'final' ? null : hash, stdout: tags[seed] ?? tag };
      },
    }), err => err instanceof Refusal && pattern.test(err.message), seed);
    assert.deepEqual(readdirSync(out), [], seed);
  }
  assert.throws(() => parseInspectArgs(['--grouped', '--shot', 'huge:9007199254740993'], dir), /integer/);
});

test('the native grouped host returns Drift’s pinned hash on an intermediate screenshot', async () => {
  const game = { dir: join(ENGINE, 'game/native'), engine: ENGINE, name: 'exact-game-native', own: false };
  const args = ['--example', 'drift', '--grouped', '--size', '96x64', '--report', '--out', join(root.dir, 'drift'),
    '--shot', 'later:61', '--shot', 'pinned:60', '--shot', 'repeat:60'];
  let result;
  try { result = await inspect(game, args, { print: () => {} }); }
  catch (err) {
    if (!err.message.includes('no adapter; fix: install a GPU driver')) throw err;
    console.error('NOT RUN: grouped inspection needs a GPU adapter');
    return;
  }
  const [later, pinned, repeat] = result.shots;
  assert.equal(later.look_report.tick, 61);
  assert.equal(pinned.hash, readFileSync(join(ENGINE, 'game/web/fixture/tests/pin.txt'), 'utf8').trim());
  assert.equal(pinned.look_report.hash, pinned.hash);
  assert.deepEqual(readFileSync(repeat.png), readFileSync(pinned.png));
  assert.equal(repeat.metrics.changed_pixels, 0);
}, 600_000);

test('inspect --report fuses real held::json output on the same invocation and removes stale reports', async () => {
  const dir = join(root.dir, 'report-game');
  const outDir = join(dir, 'out');
  mkdirSync(join(dir, 'src'), { recursive: true });
  mkdirSync(outDir, { recursive: true });
  writeFileSync(join(dir, 'src', 'main.rs'), 'fn main() {}\n');
  const game = { dir, name: 'report-game', own: false, manifest: { package: { name: 'report-game' } } };

  // Pre-seed a stale report file with matching dimensions & wrong tick; inspect must delete it before spawning.
  const finalReportPath = join(outDir, 'hero.report.json');
  writeFileSync(finalReportPath, makeHeldJson({ tick: 99, hash: 'deadbeefdeadbeef' }));

  const parsed = parseInspectArgs(['--shot', 'hero:1', '--report', '--out', outDir], dir);
  assert.equal(parsed.report, true);

  const seenArgs = [];
  let staleExistedDuringRun = true;
  let printed;
  const slots = { producer: 'solids', code: 'A-animate-capacity', used: 3, peak: 3, capacity: 3, refused: 1 };
  const rejections = [{ producer: 'other', code: 'B-limit', count: 2 }];
  const workloads = [workload, { ...workload, draws: 3, direct_vertices: 6, indirect_draws: 0 }];
  const images = [0, 32].map(shift => encodePng(makeRichRgba(16, 12, shift), 16, 12, { stored: true }));
  const result = await inspect(game, ['--shot', 'hero:1', '--shot', 'moved:45', '--report', '--json', '--out', outDir], {
    buildBin: fakeBuild,
    runShot: async (_exe, args) => {
      const i = seenArgs.length;
      seenArgs.push(args);
      if (!i) staleExistedDuringRun = existsSync(finalReportPath);
      const outPng = args[args.indexOf('--screenshot') + 1];
      const outJson = args[args.indexOf('--report') + 1];
      assert.notEqual(outJson, join(outDir, ['hero', 'moved'][i] + '.report.json'));
      writeFileSync(outPng, images[i]);
      writeFileSync(outJson, makeHeldJson({ tick: [1, 45][i], render_workload: workloads[i], capacities: i ? [slots] : undefined, rejections: i ? rejections : undefined }));
      return { hash: '0123456789abcdef' };
    },
    print: line => { printed = line; },
  });

  assert.equal(staleExistedDuringRun, false, 'preexisting stale report must be removed before native run');
  assert.equal(seenArgs.length, 2, 'one held invocation per shot');
  for (const [i, args] of seenArgs.entries()) {
    assert(args.includes('--screenshot') && args.includes('--report') && args.includes('--hash'));
    const shot = result.shots[i];
    assert.deepEqual(new Uint8Array(readFileSync(shot.png)), images[i]);
    assert.deepEqual(JSON.parse(readFileSync(shot.look_report.path, 'utf8')).render_workload, workloads[i]);
  }
  assert(existsSync(finalReportPath), 'verified report must be atomically promoted to <shot>.report.json');
  const shot = result.shots[0];
  assert.deepEqual(shot.metrics.warnings, []);
  assert.deepEqual(shot.look_report, {
    path: finalReportPath,
    tick: 1,
    phase: 1,
    view_id: 0,
    hash: '0123456789abcdef',
    total_entries: 2,
    on_screen_entries: 1,
    off_screen_entries: 1,
    truncated: false,
    producers: { solids: 1, sprites: 1 },
  });
  assert.match(formatReport(result, dir), /looks=1\/2/);
  for (const text of [printed, readFileSync(result.reportPath, 'utf8')]) {
    assert.deepEqual(JSON.parse(text).shots[1].look_report.capacities, [slots]);
    assert.deepEqual(JSON.parse(text).shots[1].look_report.rejections, rejections);
    assert.deepEqual(JSON.parse(text).shots.map(s => s.render_workload), workloads);
  }
  assert(result.shots[1].metrics.warnings.includes('A-animate-capacity'));
  assert.match(formatReport(result, dir), /animation slots=3\/3 peak=3 refused=1.*fix: .*animated_models/);
  assert.match(formatReport(result, dir), /other B-limit rejected=2/);
  result.shots[1].look_report.capacities[0].used = 2;
  assert.doesNotMatch(formatReport(result, dir), /raise the instance capacity/);
  assert.doesNotMatch(formatReport(result, dir), /capture another frame/);
  assert.match(formatReport(result, dir), /render passes=3 draws=7 direct indices=90 nonindexed vertices=12 indirect draws=2 \(inputs unknown\)/);
});

test('inspect --report emits no_on_screen_looks warning and refuses mismatched pixels, tick, hash, missing, or malformed JSON', async () => {
  const dir = join(root.dir, 'report-refusals');
  mkdirSync(join(dir, 'src'), { recursive: true });
  writeFileSync(join(dir, 'src', 'main.rs'), 'fn main() {}\n');
  const game = { dir, name: 'report-refusals', own: false, manifest: { package: { name: 'report-refusals' } } };

  // 1. All looks off-screen emits `no_on_screen_looks` warning.
  const offOut = join(dir, 'offscreen');
  const offReport = await inspect(game, ['--shot', 'off:5', '--report', '--out', offOut], {
    buildBin: async () => '/fake/bin',
    runShot: async (_exe, args) => {
      writeFileSync(args[args.indexOf('--screenshot') + 1], encodePng(makeRichRgba(16, 12), 16, 12));
      writeFileSync(
        args[args.indexOf('--report') + 1],
        makeHeldJson({
          tick: 5,
          hash: '1111222233334444',
          pixels: [16, 12],
          seen: [
            { producer: 'solids', owner: 'entity:1:0', part: 0, screen_bounds: [100, 100, 120, 120], on_screen: false },
          ],
        }),
      );
      return { hash: '1111222233334444' };
    },
    print: () => {},
  });
  assert(offReport.shots[0].metrics.warnings.includes('no_on_screen_looks'));

  // Helper for seeded fail-closed refusal cases.
  const expectRefusal = async (label, outName, writeReport, pattern, returnedHash = '1111222233334444') => {
    const out = join(dir, outName);
    mkdirSync(out, { recursive: true });
    // Pre-seed a valid-looking old report file to prove it is removed and never silently reused.
    const finalFile = join(out, 's.report.json');
    writeFileSync(finalFile, makeHeldJson({ tick: 5, hash: returnedHash, pixels: [16, 12] }));
    await assert.rejects(
      inspect(game, ['--shot', 's:5', '--report', '--out', out], {
        buildBin: async () => '/fake/bin',
        runShot: async (_exe, args) => {
          writeFileSync(args[args.indexOf('--screenshot') + 1], encodePng(makeRichRgba(16, 12), 16, 12));
          writeReport(args[args.indexOf('--report') + 1]);
          return { hash: returnedHash };
        },
        print: () => {},
      }),
      err => err instanceof Refusal && pattern.test(err.message) && /; fix: \S/.test(err.message),
      label,
    );
    assert.equal(existsSync(finalFile), false, `${label}: final report must not exist after refusal`);
  };

  // 2. Mismatched pixels (report says 32x24, PNG is 16x12).
  await expectRefusal(
    'mismatched pixels',
    'bad-pixels',
    p => writeFileSync(p, makeHeldJson({ tick: 5, hash: '1111222233334444', pixels: [32, 24] })),
    /pixels \[32x24\] disagree with PNG \[16x12\]/,
  );

  // 3. Stale-but-valid JSON with matching dimensions & hash but wrong tick.
  await expectRefusal(
    'wrong tick',
    'bad-tick',
    p => writeFileSync(p, makeHeldJson({ tick: 4, hash: '1111222233334444', pixels: [16, 12] })),
    /report tick 4 does not match requested tick 5/,
  );

  // 4. Wrong hash with matching tick and pixels!
  await expectRefusal(
    'wrong hash',
    'bad-hash',
    p => writeFileSync(p, makeHeldJson({ tick: 5, hash: 'abcdef0123456789', pixels: [16, 12] })),
    /report hash abcdef0123456789 disagrees with invocation --hash 1111222233334444/,
  );

  // 5. Missing JSON (native shot wrote no report; stale file was already deleted).
  await expectRefusal('missing json', 'missing-json', () => {}, /wrote no report JSON/);

  // 6. Malformed JSON.
  await expectRefusal('malformed json', 'malformed-json', p => writeFileSync(p, '{not valid json'), /malformed report JSON/);

  await expectRefusal('invalid slots', 'invalid-slots', p => writeFileSync(p, makeHeldJson({
    tick: 5, hash: '1111222233334444', capacities: [{ producer: 'solids', code: 'A-animate-capacity', used: 4, peak: 3, capacity: 3, refused: 1 }],
  })), /capacities/);
  await expectRefusal('missing workload', 'missing-workload', p => writeFileSync(p, makeHeldJson({
    tick: 5, hash: '1111222233334444', render_workload: null,
  })), /render_workload/);
  for (const [field, value] of Object.entries({
    render_passes: undefined, draws: -1, direct_indices: 2 ** 53, direct_vertices: 0.5, indirect_draws: 8,
  })) {
    await expectRefusal(field, field, p => writeFileSync(p, makeHeldJson({
      tick: 5, hash: '1111222233334444', render_workload: { ...workload, [field]: value },
    })), /render_workload/);
  }

  // A fresh report alone cannot identify an old PNG of the right dimensions.
  const stale = join(dir, 'stale');
  mkdirSync(stale);
  writeFileSync(join(stale, 's.png'), encodePng(makeRichRgba(16, 12), 16, 12));
  await assert.rejects(inspect(game, ['--shot', 's:1', '--report', '--out', stale], {
    buildBin: async () => '/fake/bin',
    runShot: async (_exe, args) => {
      writeFileSync(args[args.indexOf('--report') + 1], makeHeldJson());
      return { hash: '0123456789abcdef' };
    },
    print: () => {},
  }), /wrote no PNG/);

  // Direct unit check on verifyLookReport for non-finite phase & missing --hash.
  assert.throws(
    () => verifyLookReport(makeHeldJson({ tick: 5, phase: 2.0 }), { width: 16, height: 12, tick: 5, hash: '0123456789abcdef' }),
    err => err instanceof Refusal && /phase/.test(err.message),
  );
  assert.throws(
    () => verifyLookReport(makeHeldJson({ tick: 5 }), { width: 16, height: 12, tick: 5, hash: null }),
    err => err instanceof Refusal && /no valid --hash/.test(err.message),
  );
});

test('inspect locates sparse RGB changes even when the percentage rounds to zero', () => {
  const w = 100, h = 70;
  const baseline = new Uint8Array(w * h * 4);
  const frame = baseline.slice();
  frame[3] = 255; // Alpha alone is invisible in the presented RGB.
  frame[0] = 1; // Below the two-level noise floor.
  const compare = () => analyzeImage(frame, w, h, { prevRgba: baseline, hadInput: true });
  assert.equal(analyzeImage(frame, w, h).changed_pixels, null);
  assert.equal(compare().changed_pixels, 0);
  assert.equal(compare().changed_bounds, null);
  frame[4 * (w * 3 + 9) + 2] = 2;
  frame[4 * (w * h - 1)] = 255;
  const changed = compare();
  assert.equal(changed.changed_pct, 0);
  assert.equal(changed.changed_pixels, 2);
  assert.deepEqual(changed.changed_bounds, [9, 3, w, h]);
  assert(!changed.warnings.includes('input_had_no_effect'));
});

test('seeded multiline held failures keep the cause and the native fix on one line', () => {
  const stderr = [
    'the host stays on wgpu; fix: give the game a bundle',
    'the device refuses command 5: wgpu validation',
    '  WGSL crossing:8:9: error: reserved keyword',
    '    let patch = 0.5;',
    '',
    "; fix: repair this command's descriptor",
  ].join('\r\n');
  const refusal = heldRefusal(stderr, '0123456789abcdef', 1);
  assert(refusal instanceof Refusal);
  assert.equal(refusal.message,
    'held inspect shot failed (the device refuses command 5: wgpu validation | WGSL crossing:8:9: error: reserved keyword' +
    " | let patch = 0.5;); fix: repair this command's descriptor");
  const message = (err, out = '') => heldRefusal(err, out, 7).message;
  const input = 'script line 2 refused; fix: write a tick';
  for (const notice of ['no bundle: the host stays on wgpu; fix: supply a bundle', 'the host runs on the Metal screen (test)']) {
    assert.equal(message(`${notice}\n${input}`), message(input));
    assert.match(message(notice), /the host/);
  }
  assert.match(message(' ', 'asset unavailable\nmissing texture'), /asset unavailable \| missing texture\); fix: .*--held/);
  assert.match(message(''), /held inspect shot failed \(exit 7\); fix: .*--held/);
  assert.match(message('no adapter; fix: install a GPU driver: none found'), /no adapter\); fix: install a GPU driver: none found$/);
  const long = 'noise'.repeat(1000);
  const clipped = message(`failed to draw\n${long}\nunknown texture; fix: check ${long} name`);
  assert.match(clipped, /failed to draw \| .* … .* \| unknown texture\); fix: check .* … .* name$/);
  assert(clipped.length < 8300);
});

test('inspect reports the producer, authored location and source of a rejected shader', async () => {
  const out = join(root.dir, 'rejected-shader');
  const child = Bun.spawn([
    process.execPath, join(ENGINE, 'game/dev/game.mjs'), '--dir', join(ENGINE, 'game/native'),
    'inspect', '--example', 'rejected-shader', '--shot', 'bad:1', '--size', '96x64', '--out', out,
  ], { stdout: 'ignore', stderr: 'pipe' });
  const [status, error] = await Promise.all([child.exited, new Response(child.stderr).text()]);
  assert.equal(status, 2, error);
  assert.match(error, /held inspect shot failed/);
  if (error.includes('no adapter); fix: install a GPU driver')) {
    console.error('NOT RUN: inspect shader diagnostic needs a GPU adapter');
    return;
  }
  const refusal = error.trim().split('\n').at(-1);
  for (const detail of ['rain-ripples:3:16', 'reserved', '/*水🌊*/ let cast = true;"', 'correct the WGSL source']) {
    assert(refusal.includes(detail), refusal);
  }
  assert.match(refusal, /; fix: correct the WGSL source$/);
  assert.doesNotMatch(refusal, /host stays on wgpu|get_compilation_info/);
  assert(!existsSync(join(out, 'bad.png')));
}, 600_000);

test('inspect selects an example explicitly and rejects an ambiguous target', () => {
  const args = parseInspectArgs(['--example', 'dusk'], root.dir);
  assert.equal(args.example, 'dusk');
  assert.throws(() => parseInspectArgs(['--bin', 'greybox', '--example', 'dusk'], root.dir), Refusal);
});

test('inspect renders playtest saves without advancing and refuses a different world', async () => {
  const dir = join(root.dir, 'recorded');
  mkdirSync(dir, { recursive: true });
  const game = { dir, name: 'field', own: false };
  const file = join(dir, 'steps.jsonl');
  const hash = '0123456789abcdef';
  const data = { world_hash: '0x' + hash, save_b64: 'AQID', bytes: 3 };
  const reply = data => JSON.stringify({ ok: true, tick: '86', data });
  writeFileSync(file, [reply({ accepted: true }), reply(data), reply(data)].join('\n'));
  const args = ['--example', 'dusk', '--playtest', file];
  const paths = [];
  let rendered = hash;
  const run = () => inspect(game, args, {
    print: () => {},
    buildBin: async (_game, name, _env, target) => {
      assert.deepEqual([target, name], ['--example', 'dusk']);
      return fakeBuild(game, name);
    },
    runShot: async (_exe, args) => {
      const value = key => args[args.indexOf(key) + 1];
      assert.equal(value('--ticks'), '0');
      paths.push(value('--load'));
      assert.deepEqual([...readFileSync(value('--load'))], [1, 2, 3]);
      writeFileSync(value('--screenshot'), encodePng(makeRichRgba(16, 12), 16, 12));
      writeFileSync(value('--report'), makeHeldJson({ tick: 86, hash: rendered }));
      return { hash: rendered };
    },
  });
  const result = await run();
  assert.deepEqual(result.shots.map(s => s.ticks), [86, 86]);
  assert.notEqual(result.shots[0].png, result.shots[1].png);
  for (const shot of result.shots) {
    assert.deepEqual(shot.render_workload, workload);
    assert(!('save' in shot) && !('expected' in shot));
  }
  assert(!JSON.stringify(result).includes(data.save_b64));
  args.push('--grouped');
  assert.deepEqual(await run(), result);
  assert.equal(paths.length, 4, 'each save needs its own process even at equal ticks');
  rendered = '1111222233334444'; // A self-consistent native report for the wrong world.
  await assert.rejects(run(), err => err instanceof Refusal && /world hash/.test(err.message));
  assert(!existsSync(result.reportPath));
  assert(paths.every(path => !existsSync(path)));
  assert.throws(() => parseInspectArgs([...args, '--ticks', '10'], dir), Refusal);
  for (const bad of [{}, { ...data, bytes: 4 }, { ...data, world_hash: null }, { ...data, save_b64: 'AQID?' }]) {
    writeFileSync(file, reply(bad));
    assert.throws(() => parseInspectArgs(args, dir), Refusal);
  }
});
