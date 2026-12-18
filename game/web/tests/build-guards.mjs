import assert from 'node:assert/strict';
import { mkdir, mkdtemp, readFile, writeFile, rm, copyFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { parseAst } from 'rolldown/parseAst';

// Mutate the executed module, never the working tree. Imports still resolve to this tree,
// and every compiler, optimizer, bundle and guard runs through the real build function.
export function importsAt(source, file) {
  const edits = [];
  const walk = node => {
    if (!node || typeof node !== 'object') return;
    if (['ImportDeclaration', 'ExportNamedDeclaration', 'ExportAllDeclaration', 'ImportExpression'].includes(node.type) && typeof node.source?.value === 'string') {
      const spec = node.source.value;
      const target = spec.startsWith('.') ? resolve(dirname(file), spec) : import.meta.resolve(spec);
      edits.push([node.source.start, node.source.end, JSON.stringify(target)]);
    }
    for (const value of Object.values(node)) if (Array.isArray(value)) value.forEach(walk); else if (value && typeof value === 'object') walk(value);
  };
  walk(parseAst(source));
  for (const [start, end, text] of edits.sort((a, b) => b[0] - a[0])) source = source.slice(0, start) + text + source.slice(end);
  return source;
}
function change(source, from, to) {
  assert(source.includes(from), `build mutation has no target: ${from}`);
  return source.replace(from, to);
}
async function buildCase({ fault, removedGuard, record, allowance } = {}) {
  const dir = await mkdtemp(join(tmpdir(), 'game-build-guard-'));
  try {
    const records = JSON.parse(await readFile('game/web/bytes-recorded.json', 'utf8'));
    const key = record ? 'guard-stable' : 'nightly';
    if (fault === 'missing-row') delete records[key];
    const recordsFile = join(dir, 'records.json'), ledgerFile = join(dir, 'ledger.json');
    await writeFile(recordsFile, JSON.stringify(records));
    await copyFile('game/web/bytes-ledger-recorded.json', ledgerFile);
    const beforeLedger = await readFile(ledgerFile, 'utf8');
    await copyFile('game/web/fixture/Cargo.toml', join(dir, 'Cargo.toml'));
    let page = (await readFile('game/web/fixture/page.mjs', 'utf8'))
      .replace("name: 'drift'", "name: 'guard-page'")
      .replace("  html: 'index.html',\n", '')
      .replace("record: { nightly: 'nightly', stable: 'stable' }", `record: { nightly: 'nightly', stable: '${key}' }`)
      .replace("keys: { ArrowRight: 'right', KeyD: 'right', ArrowLeft: 'left', KeyA: 'left', Space: 'gust' }", "keys: { KeyS: 'SOUND', KeyA: 'ASSETS', KeyE: 'EMBED', KeyB: 'BRIDGE' }")
      .replace('!!options.rest', '!!options.SOUND');
    if (fault?.startsWith('subscriber:')) {
      const file = fault.slice('subscriber:'.length);
      if (!file.startsWith('check/')) {
        await mkdir(join(dir, 'dist', dirname(file)), { recursive: true });
        await writeFile(join(dir, 'dist', file), "import '/tune/page.mjs';");
        const html = (await readFile('game/web/index.html', 'utf8')) + `<script type="module" src="./${file}"></script>`;
        await writeFile(join(dir, 'index.html'), html);
        page = page.replace("name: 'guard-page'", "name: 'guard-page', html: 'index.html'");
      }
    }
    if (fault === 'written-text') {
      await writeFile(join(dir, 'extra.txt'), await readFile('game/dev/page.mjs'));
      page = page.replace("name: 'guard-page'", "name: 'guard-page', files: ['extra.txt']");
    }
    await writeFile(join(dir, 'page.mjs'), page);
    let source = await readFile('game/web/build.mjs', 'utf8');
    if (fault === 'history') source = change(source,
      'const compiler = await readFile(sourcePath), compilerModule = await WebAssembly.compile(compiler);',
      `const compiler = await readFile(sourcePath);
  const offset = compiler.indexOf(Buffer.from('bridge_history'));
  assert(offset >= 0, 'the hand-written bridge exports its history');
  compiler.write('bridge_missing', offset);
  const compilerModule = await WebAssembly.compile(compiler);`);
    source = source.replaceAll("'game/web/bytes-recorded.json'", JSON.stringify(recordsFile))
      .replaceAll("'game/web/bytes-ledger-recorded.json'", JSON.stringify(ledgerFile));
    if (['sound', 'assets', 'embed'].includes(fault)) source = change(source,
      'const without = await bundleJs(entry, sources, { minify })',
      `if (kind === '${fault}') sources[entry] += '\\nglobalThis.__equivalenceFault = 1;';\n      const without = await bundleJs(entry, sources, { minify })`);
    if (removedGuard === 'equivalence') source = change(source, source.split('\n').find(line => line.includes('assert(JSON.stringify(files(shipped))')), '');
    if (removedGuard === 'row') source = change(source, source.split('\n').find(line => line.includes('const recorded = recordKind && recordedRow')), '  const recorded = null;');
    if (removedGuard === 'ceiling') source = change(source, 'total.brotli > limit)', 'false)');
    if (removedGuard === 'breakdown') source = change(source, 'JSON.stringify(byteTable, null, 2)', 'JSON.stringify({ files: [] })');
    if (removedGuard === 'history') source = change(source, '  assertBridgeExports(exports);', '');
    if (fault === 'subscriber:check/index.html') source = change(source,
      'writeFile(`${dist}/check/index.html`, test.html)',
      "writeFile(`${dist}/check/index.html`, test.html + '<script src=\"/tune/page.mjs\"></script>')");
    if (fault === 'subscriber:check/host.mjs') source = change(source,
      'writeFile(`${dist}/check/${c.file}`, c.code)',
      "writeFile(`${dist}/check/${c.file}`, c.code + (c.file === 'host.mjs' ? '/* tuneFollowed */' : ''))");
    const module = join(dir, 'build.mjs');
    await writeFile(module, importsAt(source, resolve('game/web/build.mjs')));
    const args = [process.execPath, module, '--game', fault === 'history' ? 'plant-life' : dir, ...(fault === 'history' ? ['--development'] : record ? ['--record', '--toolchain', 'stable'] : ['--check']), ...(allowance ? ['--record-allowance', String(allowance.bytes), allowance.for] : [])];
    const env = { ...process.env, GAME_WEB_DIST: join(dir, 'dist'), CARGO_BUILD_JOBS: '4', CARGO_PROFILE_DEV_DEBUG: '0', CARGO_INCREMENTAL: '0' };
    if (fault === 'webgpu') {
      args.push('--webgpu', 'software');
      env.CHROME = join(dir, 'missing-chromium');
    }
    const child = Bun.spawn(args, { stdout: 'pipe', stderr: 'pipe', env });
    const watchdog = setTimeout(() => child.kill('SIGKILL'), 60000);
    const [status, out, err] = await Promise.all([child.exited, new Response(child.stdout).text(), new Response(child.stderr).text()]);
    clearTimeout(watchdog);
    const after = JSON.parse(await readFile(recordsFile, 'utf8'));
    const afterLedger = await readFile(ledgerFile, 'utf8');
    const host = await Bun.file(join(dir, 'dist/host.mjs')).exists() ? await readFile(join(dir, 'dist/host.mjs'), 'utf8') : '';
    const report = join(dir, 'dist/bytes.json');
    const table = record && await Bun.file(report).json();
    const ledger = table?.ledger && await Bun.file(join(dir, 'dist/ledger.json')).json();
    return { status, out, err, records: after, key, host, beforeLedger, afterLedger, report, table, ledger };
  } finally { await rm(dir, { recursive: true, force: true }); }
}
export async function historyGuard() {
  const accept = async removedGuard => {
    const result = await buildCase({ fault: 'history', removedGuard });
    assert.notEqual(result.status, 0, 'expected the build to refuse the missing history export');
    assert.match(result.err, /exports bridge_new without bridge_history; fix: add bridge_history/);
  };
  await accept();
  await assert.rejects(accept('history'), /expected the build to refuse the missing history export/);
  console.log(JSON.stringify({ guard: 'hand-written bridge history export', removed: 'REFUSED' }));
}
export async function descriptionGuard() {
  const clean = await buildCase();
  assert.equal(clean.status, 0, clean.err);
  for (const name of ['SOUND', 'ASSETS', 'EMBED', 'BRIDGE']) assert(clean.host.includes(name), `authored ${name} reaches the emitted host`);
  for (const fault of ['sound', 'assets', 'embed']) {
    const accept = async removedGuard => {
      const result = await buildCase({ fault, removedGuard });
      assert.notEqual(result.status, 0, `${fault}: expected the build's deletion-equivalence refusal`);
      assert.match(result.err, new RegExp(`not what it bundles to with its ${fault} glue deleted`));
    };
    await accept();
    await assert.rejects(accept('equivalence'), /expected the build's deletion-equivalence refusal/);
    console.log(JSON.stringify({ guard: `${fault} deletion equivalence`, removed: 'REFUSED' }));
  }
}
export async function missingRowGuard() {
  const accept = async removedGuard => {
    const result = await buildCase({ fault: 'missing-row', removedGuard });
    assert.notEqual(result.status, 0, 'expected the build to refuse a missing recorded row');
    assert.match(result.err, /has no "nightly" row; fix: run .*--record/);
  };
  await accept();
  await assert.rejects(accept('row'), /expected the build to refuse a missing recorded row/);
  console.log(JSON.stringify({ guard: 'recorded row lookup', removed: 'REFUSED' }));
}
export async function recordGuard() {
  const accept = async (removedGuard, allowance) => {
    const result = await buildCase({ record: true, removedGuard, allowance });
    assert.notEqual(result.status, 0, 'expected the first over-ceiling record to be refused');
    assert.match(result.err, /above.*ceiling.*--record-allowance \d+ "what exceeds the tier"/);
    const { table, ledger } = result;
    assert(table.total && table.files.length, 'a size refusal needs the measured byte table');
    assert.equal(table.within, false);
    assert.equal(table.total.brotli, table.files.reduce((sum, row) => sum + row.brotli, 0));
    assert.equal(ledger.total, table.files.find(row => row.file === 'fixture.wasm').raw);
    assert.deepEqual(ledger.rows, table.ledger.rows);
    assert(ledger.functions.length > 0);
    assert(result.err.includes(result.report) && result.err.includes('ledger.json'));
    const above = table.total.brotli - table.ceiling - 512;
    assert(result.err.includes(`remove ${above - (allowance?.bytes ?? 0)} Brotli bytes`));
    assert(result.err.includes(`--record-allowance ${Math.ceil(above / 1024) * 1024} `));
    assert(!Object.hasOwn(result.records, result.key), 'a refusal writes no byte row');
    assert.equal(result.afterLedger, result.beforeLedger, 'a refusal writes no ledger row');
  };
  await accept();
  await accept(undefined, { bytes: 1024, for: 'only part of the measured overrun' });
  const allowance = { bytes: 98 * 1024, for: 'a seeded stable baseline over its tier' };
  const blocked = await buildCase({ record: true, allowance, fault: 'webgpu' });
  assert.notEqual(blocked.status, 0, 'a requested browser check must run');
  assert.match(blocked.err, /CHROME names no browser/);
  assert(!Object.hasOwn(blocked.records, blocked.key), 'a failed browser check must leave the byte records alone');
  assert(blocked.afterLedger === blocked.beforeLedger, 'a failed browser check must leave the ledger alone');
  const allowed = await buildCase({ record: true, allowance });
  assert.equal(allowed.status, 0, allowed.err);
  assert.deepEqual(allowed.records[allowed.key].tierAllowance, allowance);
  const reference = JSON.parse(allowed.afterLedger)[allowed.key];
  assert(reference.total > 0 && !Object.hasOwn(reference, 'functions'), 'a successful recording keeps a compact ledger row');
  await assert.rejects(accept('breakdown'), /a size refusal needs the measured byte table/);
  await assert.rejects(accept('ceiling'), /expected the first over-ceiling record to be refused/);
  console.log(JSON.stringify({ guard: 'initial record ceiling', removed: 'REFUSED', tierAllowance: 'retained in row' }));
}

export async function subscriberGuard() {
  for (const file of ['extra.mjs', 'nested/extra.cjs', 'check/index.html', 'check/host.mjs']) {
    const result = await buildCase({ fault: `subscriber:${file}` });
    assert.notEqual(result.status, 0, `${file}: expected the build to refuse the tuning subscriber`);
    assert(result.err.includes(file.startsWith('check/') ? `${file} holds the tuning subscriber` : 'unclaimed delivery directory'), result.err);
  }
}

export async function textAssetGuard() {
  const result = await buildCase({ fault: 'written-text' });
  assert.notEqual(result.status, 0, 'a build-written text asset must be scanned');
  assert(result.err.includes('extra.txt holds the tuning subscriber'), result.err);
}
