// Deterministic headless visual inspection (`./game inspect`): builds the game's
// native binary once, captures one or more `--held --screenshot` frames, decodes
// each PNG directly in JS, and reports objective luminance, clipping, contrast,
// color dominance, and frame-to-frame pixel deltas alongside exact PNG paths.
import { constants, copyFileSync, existsSync, mkdirSync, mkdtempDisposableSync, readdirSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { basename, dirname, extname, join, relative, resolve } from 'node:path';
import { inflateSync } from 'node:zlib';
import { cargoEnv, Refusal } from './line.mjs';

const PNG_SIG = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);
const INSPECT_USAGE =
  './game inspect [--playtest REPLIES.jsonl | --ticks 1,45] [--input FILE] [--shot NAME:TICKS[:INPUT]] [--size WxH] [--scale S] [--out DIR] [--bin NAME | --example NAME] [--grouped] [--report] [--json]';
const MAX_REPORT_SEEN = 4096;

const u32be = (b, o) => ((b[o] << 24) | (b[o + 1] << 16) | (b[o + 2] << 8) | b[o + 3]) >>> 0;

function paeth(a, b, c) {
  const p = a + b - c;
  const pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
  return pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
}

/** Decodes an 8-bit RGB or RGBA PNG (stored or deflate-compressed) into `{ width, height, rgba }`. */
export function decodePng(input) {
  const bytes = input instanceof Uint8Array ? input : new Uint8Array(input);
  if (bytes.length < 33 || !PNG_SIG.every((v, i) => bytes[i] === v)) {
    throw new Error('not a valid PNG signature');
  }
  let pos = 8, width = 0, height = 0, bitDepth = 0, colorType = 0, sawIhdr = false, sawIend = false;
  const idat = [];
  while (pos + 12 <= bytes.length) {
    const len = u32be(bytes, pos);
    const type = String.fromCharCode(bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]);
    const dataStart = pos + 8, dataEnd = dataStart + len;
    if (dataEnd + 4 > bytes.length) throw new Error(`truncated PNG chunk ${type}`);
    if (type === 'IHDR') {
      if (len !== 13) throw new Error('malformed IHDR chunk');
      width = u32be(bytes, dataStart);
      height = u32be(bytes, dataStart + 4);
      bitDepth = bytes[dataStart + 8];
      colorType = bytes[dataStart + 9];
      const interlace = bytes[dataStart + 12];
      if (!width || !height) throw new Error('PNG dimensions must be positive');
      if (bitDepth !== 8 || (colorType !== 2 && colorType !== 6) || interlace !== 0) {
        throw new Error(`unsupported PNG format (depth=${bitDepth}, color=${colorType}, interlace=${interlace})`);
      }
      sawIhdr = true;
    } else if (type === 'IDAT') {
      idat.push(bytes.subarray(dataStart, dataEnd));
    } else if (type === 'IEND') {
      sawIend = true;
      break;
    }
    pos = dataEnd + 4;
  }
  if (!sawIhdr || !sawIend || !idat.length) throw new Error('incomplete PNG stream');

  const total = idat.reduce((sum, c) => sum + c.length, 0);
  const packed = new Uint8Array(total);
  let at = 0;
  for (const chunk of idat) {
    packed.set(chunk, at);
    at += chunk.length;
  }
  const raw = new Uint8Array(inflateSync(packed));
  const bpp = colorType === 6 ? 4 : 3;
  const stride = width * bpp;
  if (raw.length < height * (stride + 1)) throw new Error('truncated PNG image data');

  const recon = new Uint8Array(height * stride);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)];
    const srcRow = y * (stride + 1) + 1;
    const dstRow = y * stride;
    for (let x = 0; x < stride; x++) {
      const xVal = raw[srcRow + x];
      const a = x >= bpp ? recon[dstRow + x - bpp] : 0;
      const b = y > 0 ? recon[dstRow - stride + x] : 0;
      const c = x >= bpp && y > 0 ? recon[dstRow - stride + x - bpp] : 0;
      let v;
      if (filter === 0) v = xVal;
      else if (filter === 1) v = xVal + a;
      else if (filter === 2) v = xVal + b;
      else if (filter === 3) v = xVal + ((a + b) >> 1);
      else if (filter === 4) v = xVal + paeth(a, b, c);
      else throw new Error(`unknown PNG filter ${filter}`);
      recon[dstRow + x] = v & 0xff;
    }
  }
  if (bpp === 4) return { width, height, rgba: recon };
  const rgba = new Uint8Array(width * height * 4);
  for (let i = 0, j = 0; i < recon.length; i += 3, j += 4) {
    rgba[j] = recon[i];
    rgba[j + 1] = recon[i + 1];
    rgba[j + 2] = recon[i + 2];
    rgba[j + 3] = 255;
  }
  return { width, height, rgba };
}

const round1 = n => Math.round(n * 10) / 10;
const round3 = n => Math.round(n * 1000) / 1000;

/** Computes strictly objective visual diagnostics on an RGBA image buffer. */
export function analyzeImage(rgba, width, height, { prevRgba = null, hadInput = false } = {}) {
  const pixels = width * height;
  if (!pixels || rgba.length < pixels * 4) throw new Error('invalid RGBA buffer');
  let left = width, top = height, right = 0, bottom = 0;
  const hist = new Uint32Array(256);
  const buckets = new Uint32Array(4096); // 16x16x16 quantized RGB bins
  let lumaSum = 0, satSum = 0, crushed = 0, clipped = 0, changed = 0;
  const compare = prevRgba && prevRgba.length === rgba.length;

  for (let i = 0; i < pixels; i++) {
    const o = i * 4;
    const r = rgba[o], g = rgba[o + 1], b = rgba[o + 2];
    const luma = Math.min(255, Math.max(0, Math.round(0.2126 * r + 0.7152 * g + 0.0722 * b)));
    hist[luma]++;
    lumaSum += luma;
    if (luma < 6) crushed++;
    if (luma > 250) clipped++;
    const hi = r > g ? (r > b ? r : b) : (g > b ? g : b);
    const lo = r < g ? (r < b ? r : b) : (g < b ? g : b);
    if (hi > 0) satSum += (hi - lo) / hi;
    buckets[((r >> 4) << 8) | ((g >> 4) << 4) | (b >> 4)]++;
    if (compare) {
      const dr = Math.abs(r - prevRgba[o]);
      const dg = Math.abs(g - prevRgba[o + 1]);
      const db = Math.abs(b - prevRgba[o + 2]);
      if (dr >= 2 || dg >= 2 || db >= 2) {
        changed++;
        const x = i % width, y = Math.floor(i / width);
        left = Math.min(left, x);
        top = Math.min(top, y);
        right = Math.max(right, x + 1);
        bottom = y + 1;
      }
    }
  }

  const percentile = frac => {
    const target = Math.max(1, Math.ceil(pixels * frac));
    let acc = 0;
    for (let v = 0; v < 256; v++) {
      acc += hist[v];
      if (acc >= target) return v;
    }
    return 255;
  };
  let maxBucket = 0;
  for (let i = 0; i < buckets.length; i++) if (buckets[i] > maxBucket) maxBucket = buckets[i];

  const p05 = percentile(0.05);
  const p50 = percentile(0.50);
  const p95 = percentile(0.95);
  const contrast = p95 - p05;
  const crushed_black_pct = round1((crushed * 100) / pixels);
  const clipped_white_pct = round1((clipped * 100) / pixels);
  const dominant_color_pct = round1((maxBucket * 100) / pixels);
  const changed_pct = compare ? round1((changed * 100) / pixels) : null;

  const warnings = [];
  if (dominant_color_pct >= 95 || contrast < 6) warnings.push('blank_or_uniform');
  if (p95 < 24 || crushed_black_pct >= 85) warnings.push('too_dark');
  if (clipped_white_pct >= 20) warnings.push('clipped_exposure');
  if (hadInput && compare && changed === 0) warnings.push('input_had_no_effect');

  return {
    width,
    height,
    mean_luma: round1(lumaSum / pixels),
    p05,
    p50,
    p95,
    contrast,
    crushed_black_pct,
    clipped_white_pct,
    dominant_color_pct,
    mean_saturation: round3(satSum / pixels),
    changed_pct,
    changed_pixels: compare ? changed : null,
    changed_bounds: changed ? [left, top, right, bottom] : null,
    warnings,
  };
}

/** Parses `./game inspect` CLI options and resolves the list of shots to capture. */
export function parseInspectArgs(argv, gameDir) {
  let playtest = null, ticks = null, input = null, size = null, scale = null, out = null, bin = null, example = null, json = false, report = false;
  let grouped = false;
  const explicitShots = [];
  const need = (flag, i) => {
    if (i + 1 >= argv.length) throw new Refusal(`${flag} needs a value`, INSPECT_USAGE);
    return argv[i + 1];
  };
  const parseTicksInt = (text, label) => {
    if (!/^\d+$/.test(text)) throw new Refusal(`${label} ${JSON.stringify(text)} is not a non-negative integer`, INSPECT_USAGE);
    return Number(text);
  };

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === '--json') json = true;
    else if (arg === '--report') report = true;
    else if (arg === '--grouped') grouped = true;
    else if (arg === '--playtest') playtest = resolve(gameDir, need(arg, i++));
    else if (arg === '--ticks') {
      const raw = need(arg, i++);
      ticks = raw.split(',').filter(Boolean).map(t => parseTicksInt(t.trim(), '--ticks'));
      if (!ticks.length) throw new Refusal('--ticks needs at least one tick number', INSPECT_USAGE);
    } else if (arg === '--input') {
      input = resolve(gameDir, need(arg, i++));
    } else if (arg === '--size') {
      size = need(arg, i++);
      if (!/^\d+x\d+$/.test(size)) throw new Refusal(`--size ${JSON.stringify(size)} must be WxH`, INSPECT_USAGE);
    } else if (arg === '--scale') {
      scale = need(arg, i++);
      if (!Number.isFinite(Number(scale)) || Number(scale) <= 0) throw new Refusal(`--scale ${JSON.stringify(scale)} must be positive`, INSPECT_USAGE);
    } else if (arg === '--out') {
      out = resolve(gameDir, need(arg, i++));
    } else if (arg === '--bin' || arg === '--example') {
      if (bin !== null || example !== null) throw new Refusal('choose one inspect target', INSPECT_USAGE);
      const name = need(arg, i++);
      if (!name || name.startsWith('-')) throw new Refusal(`${arg} needs a target name`, INSPECT_USAGE);
      if (arg === '--example') example = name;
      else bin = name;
    } else if (arg === '--shot') {
      const raw = need(arg, i++);
      const parts = raw.split(':');
      if (parts.length < 2 || parts.length > 3) {
        throw new Refusal(`--shot ${JSON.stringify(raw)} must be NAME:TICKS[:INPUT]`, INSPECT_USAGE);
      }
      const [name, tickText, scriptPath] = parts;
      if (!/^[a-zA-Z0-9._-]+$/.test(name)) {
        throw new Refusal(`--shot name ${JSON.stringify(name)} must use letters, digits, ., _, or -`, INSPECT_USAGE);
      }
      explicitShots.push({
        name,
        ticks: parseTicksInt(tickText, '--shot ticks'),
        input: scriptPath ? resolve(gameDir, scriptPath) : null,
      });
    } else {
      throw new Refusal(`inspect has no option ${JSON.stringify(arg)}`, INSPECT_USAGE);
    }
  }

  if (input && !existsSync(input)) {
    throw new Refusal(`input script ${input} does not exist`, 'pass an existing held input script to --input');
  }
  for (const shot of explicitShots) {
    if (shot.input && !existsSync(shot.input)) {
      throw new Refusal(`shot ${shot.name} input script ${shot.input} does not exist`, 'pass an existing script path in --shot NAME:TICKS:INPUT');
    }
  }

  let shots;
  if (playtest) {
    if (ticks || input || explicitShots.length) {
      throw new Refusal('--playtest supplies its own shots, ticks and inputs', INSPECT_USAGE);
    }
    shots = playtestShots(playtest);
    report = true;
  } else if (explicitShots.length) {
    shots = explicitShots;
  } else if (ticks) {
    shots = ticks.map((t, idx) => ({
      name: ticks.length === 2 && ticks[0] === 1 && ticks[1] === 45 ? ['start', 'settled'][idx] : `t${t}`,
      ticks: t,
      input: input && (ticks.length === 1 || idx > 0) ? input : null,
    }));
  } else {
    shots = [
      { name: 'start', ticks: 1, input: null },
      { name: 'settled', ticks: 45, input },
    ];
    // Auto-discover optional `<game>/inspect/*.script` shots when no explicit `--input` or `--shot` was passed.
    const scriptsDir = join(gameDir, 'inspect');
    if (!input && existsSync(scriptsDir)) {
      const files = readdirSync(scriptsDir).filter(f => f.endsWith('.script')).sort();
      for (const file of files) {
        const stem = basename(file, '.script');
        if (/^[a-zA-Z0-9._-]+$/.test(stem) && !shots.some(s => s.name === stem)) {
          shots.push({ name: stem, ticks: 45, input: join(scriptsDir, file) });
        }
      }
    }
  }

  const names = new Set();
  for (const { name, ticks } of shots) {
    if (grouped && !Number.isSafeInteger(ticks)) {
      throw new Refusal(`shot ${name} needs an exact integer tick for grouping`, 'use a tick at most 9007199254740991');
    }
    const key = name.toLowerCase();
    if (names.has(key)) {
      throw new Refusal(`shot ${name} would overwrite another shot`, 'use distinct shot names even when ignoring case, or list each tick once');
    }
    names.add(key);
  }
  return { shots, size, scale, out: out ?? join(gameDir, 'target', 'inspect'), bin, example, json, report, grouped };
}

const normalizeHash = value => typeof value === 'string' ? value.trim().toLowerCase().replace(/^0x/, '') : '';

/** One frame per export_save reply, including different branches at the same tick. */
function playtestShots(path) {
  const fix = 'capture a JSONL playtest session with export_save at each desired frame';
  if (!existsSync(path)) throw new Refusal(`no playtest transcript at ${path}`, fix);
  const shots = [];
  for (const [index, line] of readFileSync(path, 'utf8').split('\n').entries()) {
    if (!line.trim()) continue;
    let reply;
    try { reply = JSON.parse(line); }
    catch { throw new Refusal(`invalid JSON on playtest line ${index + 1}`, fix); }
    if (reply?.ok !== true) throw new Refusal(`unsuccessful playtest reply on line ${index + 1}`, fix);
    const { save_b64, bytes, world_hash } = reply.data ?? {};
    if (save_b64 === undefined) continue;
    const ticks = Number(reply.tick);
    const expected = normalizeHash(world_hash);
    const save = typeof save_b64 === 'string' ? Buffer.from(save_b64, 'base64') : null;
    if (!/^\d+$/.test(reply.tick) || !Number.isSafeInteger(ticks) || !/^[0-9a-f]{16}$/.test(expected)
        || !save?.length || save.length !== bytes || save.toString('base64') !== save_b64) {
      throw new Refusal(`invalid save, tick or world hash on playtest line ${index + 1}`, fix);
    }
    shots.push({ name: `save${shots.length + 1}-t${ticks}`, ticks, input: null, expected, save });
  }
  if (!shots.length) throw new Refusal('playtest transcript contains no exported saves', fix);
  return shots;
}

/** Verifies a native `--report` JSON artifact against the shot's PNG dimensions, tick, and `--hash`. */
export function verifyLookReport(rawText, { width, height, tick, hash, name = 'shot' }) {
  let data;
  try {
    data = JSON.parse(rawText);
  } catch (err) {
    throw new Refusal(
      `shot ${name} wrote malformed report JSON (${err?.message ?? err})`,
      'update exact_game_native so --report writes valid JSON matching held::json',
    );
  }
  if (!data || typeof data !== 'object' || Array.isArray(data)) {
    throw new Refusal(`shot ${name} report JSON is not an object`, 'ensure --report emits held::json object output');
  }
  if (!Array.isArray(data.pixels) || data.pixels.length !== 2 || !data.pixels.every(n => Number.isInteger(n) && n > 0)) {
    throw new Refusal(`shot ${name} report JSON has invalid pixels field`, 'ensure held::json writes pixels: [width, height]');
  }
  if (data.pixels[0] !== width || data.pixels[1] !== height) {
    throw new Refusal(
      `shot ${name} report pixels [${data.pixels[0]}x${data.pixels[1]}] disagree with PNG [${width}x${height}]`,
      'capture --screenshot and --report in one held run with matching viewport size',
    );
  }
  if (!Number.isSafeInteger(data.tick) || data.tick < 0 || data.tick !== tick) {
    throw new Refusal(
      `shot ${name} report tick ${JSON.stringify(data.tick)} does not match requested tick ${tick}`,
      'remove stale report files and capture --report on the same held invocation',
    );
  }
  if (typeof data.phase !== 'number' || !Number.isFinite(data.phase) || data.phase < 0 || data.phase > 1) {
    throw new Refusal(`shot ${name} report phase ${JSON.stringify(data.phase)} is not finite in 0..=1`, 'ensure held::json writes a finite phase');
  }
  if (!Number.isSafeInteger(data.view_id) || data.view_id < 0) {
    throw new Refusal(`shot ${name} report view_id ${JSON.stringify(data.view_id)} is missing or invalid`, 'ensure held::json writes view_id');
  }
  const reportHash = normalizeHash(data.hash);
  const shotHash = normalizeHash(hash);
  if (!/^[0-9a-f]{16}$/.test(reportHash)) {
    throw new Refusal(`shot ${name} report hash ${JSON.stringify(data.hash)} is not a 16-hex simulation hash`, 'ensure held::json writes hash as 16 lowercase hex digits');
  }
  if (!/^[0-9a-f]{16}$/.test(shotHash)) {
    throw new Refusal(`shot ${name} produced no valid --hash output to verify report identity`, 'pass --hash alongside --report on the held native run');
  }
  if (reportHash !== shotHash) {
    throw new Refusal(
      `shot ${name} report hash ${reportHash} disagrees with invocation --hash ${shotHash}`,
      'ensure --report and --hash come from the same held native run',
    );
  }
  if (!Number.isSafeInteger(data.total_entries) || data.total_entries < 0 || typeof data.truncated !== 'boolean' || !Array.isArray(data.seen)) {
    throw new Refusal(`shot ${name} report JSON is missing total_entries, truncated, or seen[]`, 'rebuild the game binary against current exact_game_native');
  }
  if (data.seen.length > MAX_REPORT_SEEN || (data.truncated ? data.total_entries <= data.seen.length : data.seen.length !== data.total_entries)) {
    throw new Refusal(`shot ${name} report seen count (${data.seen.length}) is inconsistent with total_entries (${data.total_entries}) and truncated (${data.truncated})`, 'check held::json truncation cap');
  }
  let onScreen = 0;
  let offScreen = 0;
  const counts = new Map();
  for (let i = 0; i < data.seen.length; i++) {
    const entry = data.seen[i];
    const okBounds = Array.isArray(entry?.screen_bounds) && entry.screen_bounds.length === 4 && entry.screen_bounds.every(n => typeof n === 'number' && Number.isFinite(n));
    if (!entry || typeof entry.producer !== 'string' || !entry.producer || typeof entry.owner !== 'string' || !Number.isInteger(entry.part) || entry.part < 0 || !okBounds || typeof entry.on_screen !== 'boolean') {
      throw new Refusal(`shot ${name} report seen[${i}] is malformed`, 'ensure held::json emits { producer, owner, part, screen_bounds, on_screen }');
    }
    if (entry.on_screen) onScreen++; else offScreen++;
    counts.set(entry.producer, (counts.get(entry.producer) ?? 0) + 1);
  }
  const producers = Object.fromEntries([...counts.entries()].sort(([a], [b]) => a.localeCompare(b)));
  const { capacities, rejections } = data;
  const count = n => Number.isSafeInteger(n) && n >= 0;
  const named = entry => typeof entry?.producer === 'string' && typeof entry.code === 'string' && entry.code.length > 0;
  if (capacities !== undefined && (!Array.isArray(capacities) || !capacities.every(s => named(s)
    && [s.used, s.peak, s.capacity, s.refused].every(count) && s.capacity > 0 && s.used <= s.peak && s.peak <= s.capacity))) {
    throw new Refusal('shot ' + name + ' report has invalid capacities', 'rebuild against current exact_game_native');
  }
  if (rejections !== undefined && (!Array.isArray(rejections) || !rejections.every(r => named(r) && count(r.count) && r.count > 0))) {
    throw new Refusal('shot ' + name + ' report has invalid rejections', 'rebuild against current exact_game_native');
  }
  const { render_passes, draws, direct_indices, direct_vertices, indirect_draws } = data.render_workload ?? {};
  const workload = { render_passes, draws, direct_indices, direct_vertices, indirect_draws };
  if (!Object.values(workload).every(n => Number.isSafeInteger(n) && n >= 0) || indirect_draws > draws) {
    throw new Refusal(
      `shot ${name} report has missing or invalid render_workload counts`,
      'rebuild against current exact_game_native and ensure the counts fit non-negative safe integers',
    );
  }
  return {
    tick: data.tick,
    phase: data.phase,
    view_id: data.view_id,
    hash: reportHash,
    total_entries: data.total_entries,
    on_screen_entries: onScreen,
    off_screen_entries: offScreen,
    truncated: data.truncated,
    producers,
    ...(capacities && { capacities }),
    ...(rejections && { rejections }),
    render_workload: workload,
  };
}

/** Resolves the native binary name declared by the game's manifest or `src/main.rs`. */
export function binaryName(game, override = null) {
  if (override) return override;
  const bins = Array.isArray(game.manifest?.bin) ? game.manifest.bin : [];
  if (bins.length && typeof bins[0]?.name === 'string') return bins[0].name;
  if (existsSync(join(game.dir, 'src/main.rs'))) return game.name;
  throw new Refusal(
    'the game has no native binary to inspect (no src/main.rs or [[bin]])',
    'add src/main.rs calling exact_game_native::run as the starter has it',
  );
}

/** Builds the game's native binary once via Cargo and returns its executable path. */
async function defaultBuildBin(game, binName, env, target) {
  const manifest = game.own
    ? ['--locked', '--manifest-path', game.file]
    : ['--manifest-path', join(game.engine, 'game/Cargo.toml'), '-p', game.name];
  const command = ['cargo', 'build', ...manifest, target, binName, '--message-format=json-render-diagnostics'];
  const proc = Bun.spawn(command, {
    cwd: game.dir,
    stdout: 'pipe',
    stderr: 'inherit',
    env: { ...env, CARGO_BUILD_JOBS: env.CARGO_BUILD_JOBS ?? '4' },
  });
  const [stdout, code] = await Promise.all([new Response(proc.stdout).text(), proc.exited]);
  if (code !== 0) {
    throw new Refusal(`cargo build ${target} ${binName} failed`, 'read the compiler output above');
  }
  for (const line of stdout.split('\n').reverse()) {
    if (!line.startsWith('{')) continue;
    let msg;
    try { msg = JSON.parse(line); } catch { continue; }
    if (msg.reason === 'compiler-artifact' && msg.target?.name === binName && msg.target.kind?.includes(target.slice(2)) && msg.executable) {
      return msg.executable;
    }
  }
  throw new Refusal(`cargo build produced no executable for ${target} ${binName}`, 'check the target name in Cargo.toml or the game directory');
}

// Cargo can replace the binary between launches. Keep one copy beside its assets.
function copyExecutable(built) {
  const copy = join(dirname(built), `.inspect-${crypto.randomUUID()}${extname(built)}`);
  try {
    copyFileSync(built, copy, constants.COPYFILE_EXCL | constants.COPYFILE_FICLONE);
  } catch (err) {
    throw new Refusal(`cannot copy ${built} for inspection (${err.code})`,
      err.code === 'ENOENT' ? 'rerun inspect after other builds finish' : 'check free space and write access in the build directory');
  }
  return { path: copy, [Symbol.dispose]: () => rmSync(copy, { force: true }) };
}

/** Keep a failed shot's cause and fix together on the CLI's single refusal line. */
export function heldRefusal(stderr, stdout, code) {
  const lines = (stderr.trim() || stdout.trim()).split(/[\r\n\u2028\u2029]+/).map(line => line.trim());
  // The native host announces its screen before it reads the input script.
  if (lines.length > 1 && (lines[0].startsWith('the host runs on the ') || lines[0].includes(': the host stays on wgpu'))) {
    lines.shift();
  }
  const start = lines.findLastIndex(line => /^the device refuses command \d+:/.test(line));
  const last = lines.at(-1);
  const marker = '; fix: ';
  const at = last.lastIndexOf(marker);
  const fix = at < 0 ? 'run the binary with --held directly to inspect the error' : last.slice(at + marker.length);
  if (at >= 0) lines[lines.length - 1] = last.slice(0, at);
  const cause = lines.slice(Math.max(0, start)).filter(Boolean).join(' | ') || `exit ${code}`;
  const clip = text => text.length <= 4096 ? text : `${text.slice(0, 2048)} … ${text.slice(-2048)}`;
  return new Refusal(`held inspect shot failed (${clip(cause)})`, clip(fix));
}

/** Runs one `--held` capture shot against the built native binary. */
async function defaultRunShot(executable, args, cwd, env) {
  const proc = Bun.spawn([executable, ...args], { cwd, stdout: 'pipe', stderr: 'pipe', env });
  const [stdout, stderr, code] = await Promise.all([
    new Response(proc.stdout).text(),
    new Response(proc.stderr).text(),
    proc.exited,
  ]);
  if (code !== 0) throw heldRefusal(stderr, stdout, code);
  const hash = stdout.trim().split('\n').find(l => /^[0-9a-f]{16}$/i.test(l.trim()))?.trim() ?? null;
  return { hash, stdout, stderr };
}

/** Formats a compact terminal summary with exact PNG paths and objective diagnostics. */
export function formatReport(report, cwd) {
  const rel = p => relative(cwd, p) || p;
  const lines = [`inspect: ${report.game} (${report.shots.length} shot${report.shots.length === 1 ? '' : 's'} -> ${rel(report.out)})`];
  for (const s of report.shots) {
    const m = s.metrics;
    const pct = m.changed_pixels && m.changed_pct === 0 ? '<0.1' : m.changed_pct?.toFixed(1);
    const delta = m.changed_pct === null ? '' : ` delta=${m.changed_pixels}px (${pct}%)`;
    const hash = s.hash ? ` hash=${s.hash}` : '';
    const looks = s.look_report ? ` looks=${s.look_report.on_screen_entries}/${s.look_report.total_entries}${s.look_report.truncated ? '+' : ''}` : '';
    const warn = m.warnings.length ? ` WARN=[${m.warnings.join(',')}]` : ' ok';
    lines.push(
      `  ${s.name} (t=${s.ticks}): ${rel(s.png)} (${m.width}x${m.height}) ` +
        `luma=${m.mean_luma.toFixed(0)} [p5=${m.p05} p50=${m.p50} p95=${m.p95}] ` +
        `black=${m.crushed_black_pct.toFixed(1)}% white=${m.clipped_white_pct.toFixed(1)}% ` +
        `dom=${m.dominant_color_pct.toFixed(1)}% sat=${m.mean_saturation.toFixed(2)}${delta}${hash}${looks}${warn}`,
    );
    for (const r of s.look_report?.rejections ?? []) {
      lines.push(`    ${r.producer} ${r.code} rejected=${r.count}`);
    }
    for (const slots of s.look_report?.capacities ?? []) {
      const animation = slots.code === 'A-animate-capacity';
      const fix = animation && slots.refused && slots.used === slots.capacity
        ? ' fix: raise the instance capacity in animated_models or socket_models, or retain fewer ModelLook owners'
        : '';
      const label = animation ? 'animation slots' : slots.code;
      lines.push(`    ${slots.producer} ${label}=${slots.used}/${slots.capacity} peak=${slots.peak} refused=${slots.refused}${fix}`);
    }
    const w = s.render_workload;
    if (w) {
      lines.push(
        `    render passes=${w.render_passes} draws=${w.draws} direct indices=${w.direct_indices} nonindexed vertices=${w.direct_vertices} ` +
          `indirect draws=${w.indirect_draws}${w.indirect_draws ? ' (inputs unknown)' : ''}`,
      );
    }
  }
  lines.push(`report: ${rel(report.reportPath)}`);
  return lines.join('\n');
}

/** Each input starts a separate held clock. Save replies always start their own. */
async function captureGroup(shots, opts, stage, run) {
  const [first] = shots;
  const targets = [...new Set(shots.map(s => s.ticks))].sort((a, b) => a - b);
  const png = join(stage, `${first.name}.png`);
  const report = join(stage, `${first.name}.report.json`);
  const args = ['--held', '--hash', '--screenshot', png];
  const grouped = opts.grouped && !first.save;
  if (grouped) args.push('--capture-at', targets.join(','));
  else args.push('--ticks', first.save ? '0' : String(first.ticks));
  if (opts.report) args.push('--report', report);
  if (first.input) args.push('--input', first.input);
  if (opts.size) args.push('--size', opts.size);
  if (opts.scale) args.push('--scale', opts.scale);
  const save = join(stage, 'playtest.save');
  if (first.save) {
    writeFileSync(save, first.save, { flag: 'wx', mode: 0o600 });
    args.push('--load', save);
  }
  const { hash, stdout = '' } = await run(args);
  if (first.save) rmSync(save, { force: true });
  const last = targets.pop();
  const hashes = new Map([[last, hash]]);
  if (grouped) {
    const tags = stdout.split(/\r?\n/).filter(line => line.startsWith('exact-inspect '));
    const invalid = () => new Refusal(`group starting with ${first.name} has missing or invalid capture hashes`,
      'use a native host with --capture-at support or omit --grouped');
    if (tags.length !== targets.length || !/^[0-9a-f]{16}$/i.test(hash)) throw invalid();
    for (const [i, tick] of targets.entries()) {
      const match = /^exact-inspect (\d+) ([0-9a-f]{16})$/i.exec(tags[i]);
      if (match?.[1] !== String(tick)) throw invalid();
      hashes.set(tick, match[2]);
    }
  }
  for (const shot of shots) {
    const suffix = shot.ticks === last ? '' : `.${shot.ticks}`;
    shot.capture = { png: png + suffix, report: report + suffix, hash: hashes.get(shot.ticks) };
  }
}

/** `./game inspect`: builds once, captures deterministic `--held` screenshots, and prints objective diagnostics. */
export async function inspect(game, argv = [], seams = {}) {
  const { env = process.env, buildBin = defaultBuildBin, runShot = defaultRunShot, print = console.log } = seams;
  const opts = parseInspectArgs(argv, game.dir);
  const reportPath = join(opts.out, 'report.json');
  rmSync(reportPath, { force: true });
  const binName = opts.example ?? binaryName(game, opts.bin);
  const cargo = cargoEnv(game, [], env);
  const built = await buildBin(game, binName, cargo, opts.example ? '--example' : '--bin');

  mkdirSync(opts.out, { recursive: true });
  const results = [];
  let previous = null;
  const key = shot => opts.grouped && !shot.save ? shot.input : shot;
  const groups = Map.groupBy(opts.shots, key);
  const pending = new Map();
  const keep = (source, target) => {
    if (!opts.grouped) return renameSync(source, target);
    // Two names at one tick own independent files, even if one is edited later.
    if (pending.has(source)) {
      const copy = `${source}.copy${pending.size}`;
      copyFileSync(source, copy);
      source = copy;
    }
    pending.set(source, target);
  };
  {
    using stage = mkdtempDisposableSync(join(opts.out, '.inspect-'));
    for (const shot of opts.shots) {
      shot.png = join(opts.out, `${shot.name}.png`);
      shot.report = join(opts.out, `${shot.name}.report.json`);
      rmSync(shot.png, { force: true });
      if (opts.report) rmSync(shot.report, { force: true });
    }
    using copy = groups.size > 1 ? copyExecutable(built) : null;
    const executable = copy?.path ?? built;
    for (const shot of opts.shots) {
      if (!shot.capture) {
        await captureGroup(groups.get(key(shot)), opts, stage.path, args => runShot(executable, args, game.dir, env));
      }
      // Playtest saves and expected hashes stay out of the published summary.
      const { name, ticks, input, png, capture } = shot;
      const { hash } = capture;
      if (shot.expected && normalizeHash(hash) !== shot.expected) {
        throw new Refusal(`shot ${name} world hash ${hash} differs from playtest ${shot.expected}`,
          'use a game and build compatible with the saved state');
      }
      if (!existsSync(capture.png)) {
        throw new Refusal(`shot ${name} wrote no PNG to ${capture.png}`, 'check that src/main.rs forwards CLI flags through exact_game_native::run');
      }
      let decoded;
      try { decoded = decodePng(readFileSync(capture.png)); }
      catch (err) {
        throw new Refusal(`shot ${name} wrote an unreadable PNG (${err.message})`, 'check the native --screenshot output');
      }
      const { width, height, rgba } = decoded;
      const metrics = analyzeImage(rgba, width, height, {
        prevRgba: previous?.width === width && previous.height === height ? previous.rgba : null,
        hadInput: Boolean(input),
      });
      const result = { name, ticks, input, png, hash, metrics };
      if (opts.report) {
        if (!existsSync(capture.report)) {
          throw new Refusal(`shot ${name} wrote no report JSON to ${capture.report}`,
            'check that src/main.rs forwards --report through exact_game_native::run');
        }
        const identity = { width, height, tick: ticks, hash, name };
        const { render_workload, ...verified } = verifyLookReport(readFileSync(capture.report, 'utf8'), identity);
        keep(capture.report, shot.report);
        if (verified.total_entries > 0 && verified.on_screen_entries === 0) {
          metrics.warnings.push('no_on_screen_looks');
        }
        for (const entry of [...(verified.rejections ?? []), ...(verified.capacities ?? [])]) {
          if ((entry.count || entry.refused) && !metrics.warnings.includes(entry.code)) metrics.warnings.push(entry.code);
        }
        result.look_report = { path: shot.report, ...verified };
        result.render_workload = render_workload;
      }
      previous = decoded;
      results.push(result);
      keep(capture.png, png);
    }
    for (const [source, target] of pending) renameSync(source, target);
  }

  const report = { game: game.name, ...(opts.example ? { example: opts.example } : {}), out: opts.out, reportPath, shots: results };
  writeFileSync(reportPath, `${JSON.stringify(report, null, 2)}\n`);
  print(opts.json ? JSON.stringify(report, null, 2) : formatReport(report, game.dir));
  return report;
}
