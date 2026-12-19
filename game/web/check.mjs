import { assertBunVersion } from './bun-pin.mjs';
import assert from 'node:assert/strict';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { basename, join, resolve } from 'node:path';
import { lifecycle } from './tests/lifecycle.mjs';
import { fix2Checks } from './tests/fix2.mjs';
import { roundChecks } from './tests/round.mjs';
import { acceptance, builtAborts, durableStore, seeds, tableFaults } from './tests/browser.mjs';
import { assertDeliveryReportComplete, assertMessagesRun, ownedCases, RUN_BY_A_GAME } from './tests/messages.mjs';
import { Steps, deadlineSeeds } from './tests/steps.mjs';
import { pageHeaders, serve, servedFile } from './build.mjs';
import { heardChecks } from './tests/heard.mjs';
import { cases as banks } from './tests/banks.mjs';
import { authoredShaders, startChecks, startServed } from './tests/start.mjs';
import { checkRequestedGame } from './tests/page.mjs';
import { Owner } from '../scripts/check-owner.mjs';
import { ownedDirectory, ownedServer, reportCleanup } from '../scripts/check-resources.mjs';

assertBunVersion();
const { seed, record } = await checkRequestedGame([...seeds, ...deadlineSeeds]);
const { chromium: choose } = await import('../../tools/browser/launch.mjs');

const owner = new Owner(), steps = new Steps(seed, owner), started = performance.now();
let server, directory, delivery, checks, report;
const run = (args, dist = delivery) => steps.build(args, dist);
const outcome = await owner.run(async () => {
  directory = await ownedDirectory(owner, resolve('game/web/dist/run-')).ready;
  delivery = join(directory, 'delivery');
  checks = join(directory, 'checks');
  await mkdir(checks, { recursive: true });
  const selected = choose({ needs: ['gpu'] });
  assert(!selected.unavailable, selected.unavailable);
  const requested = [], faults = tableFaults(delivery), policed = startServed(checks, delivery);
  const from = async (root, path, prefix = '') => {
    if (prefix && path !== prefix && !path.startsWith(prefix + '/')) return;
    const file = servedFile(root, prefix ? path.slice(prefix.length) || '/' : path);
    if (!file) return;
    const body = Bun.file(file);
    if (!await body.exists()) return;
    return new Response(body, { headers: pageHeaders(body) });
  };
  server = await ownedServer(owner, () => serve(0, delivery, async path => {
    requested.push(path);
    return await faults(path) ?? await policed(path)
      ?? await from(join(directory, 'kept'), path, '/kept')
      ?? await from(join(directory, 'sounding'), path, '/sounding')
      ?? await from(join(directory, 'bridge'), path, '/bridge')
      ?? await from(join(directory, 'looks'), path, '/looks')
      ?? await from(checks, path);
  })).ready;
  const origin = `http://127.0.0.1:${server.port}`;
  console.error(JSON.stringify({ step: 'server', port: server.port, directory: basename(directory) }));
  if (deadlineSeeds.includes(seed)) {
    await writeFile(`${checks}/index.html`, '<!doctype html><title>deadline seed</title>');
    const browser = await steps.launch(selected.executable, 'seed');
    const page = await browser.newPage();
    await page.goto(origin);
    if (seed === 'close-never-settles') await steps.close('seed');
    else await steps.group('seed', () => Promise.resolve());
    throw Error('seed was not refused');
  }
  await run([process.execPath, 'game/web/tests/wire.mjs']);
  if (!seed) await authoredShaders(steps, selected.executable);
  // The layered example: a page's frames are a window's, and the ring draws them (LLP 1183.006 lane 0).
  await run([process.execPath, 'game/2d/tests/layered.mjs']);
  await run([process.execPath, 'game/post/tests/lit.mjs']);
  await run([process.execPath, 'game/3d/tests/page.mjs']);
  // The mixer the sounding page loads for each way its sounds reach it, and what its audio thread then plays: a case is a build.
  for (const name of Object.keys(banks)) await run([process.execPath, 'game/web/tests/banks.mjs', name]);
  const checkStore = async (label, flags, result) => {
    await run([process.execPath, 'game/web/build.mjs', '--game', 'drift', ...flags, '--store'], join(directory, 'kept'));
    const storeBrowser = await steps.launch(selected.executable, `${label}.durable-store`);
    await steps.group(`${label}.durable-store`, () => durableStore(storeBrowser, `${origin}/kept`));
    result.checks.push('durable-store');
    await steps.close(`${label}.durable-store`);
  };
  await run([process.execPath, 'game/web/build.mjs', '--game', 'drift', '--development', '--check']);
  let browser = await steps.launch(selected.executable, 'development');
  const development = await steps.group('development.acceptance', () => acceptance(browser, origin, '', 'development', delivery, requested, checks));
  assert.equal(development.failures.length, 0, JSON.stringify(development.failures));
  await steps.close('development');
  await checkStore('development', ['--development', '--check'], development);
  console.log(JSON.stringify({ profile: 'development', checks: development.checks, failures: development.failures }));
  const runDelivery = async (label, flags) => {
    const begin = performance.now();
    await run([process.execPath, 'game/web/build.mjs', '--game', 'drift', ...flags]);
    assert.equal(JSON.parse(await readFile(`${delivery}/bytes.json`, 'utf8')).seed, seed || null, 'a seeded build says so');
    // Whether a panic aborts at once is the built delivery's, whichever toolchain selected it.
    const aborts = await builtAborts(delivery);
    // A page's start under other HTML: where its early worker comes from, a policy, and a start that fails (tests/start.mjs).
    browser = await steps.launch(selected.executable, `${label}.start`);
    const start = await steps.group(`${label}.start`, () => startChecks(browser, origin, checks, seed));
    console.log(JSON.stringify({ delivery: label, start }));
    assert(start.every(r => r.status === 'PASS'), JSON.stringify(start.filter(r => r.status !== 'PASS')));
    await steps.close(`${label}.start`);
    browser = await steps.launch(selected.executable, `${label}.fixes`);
    const fixes = await steps.group(`${label}.fixes`, () => fix2Checks(browser, origin));
    console.log(JSON.stringify({ delivery: label, fixes }));
    assert(fixes.every(r => r.status === 'PASS'), JSON.stringify(fixes.filter(r => r.status !== 'PASS')));
    await steps.close(`${label}.fixes`);
    browser = await steps.launch(selected.executable, `${label}.round`);
    const round = await steps.group(`${label}.round`, () => roundChecks(browser, origin, aborts));
    console.log(JSON.stringify({ delivery: label, round }));
    assert(round.every(r => r.status === 'PASS'), JSON.stringify(round.filter(r => r.status !== 'PASS')));
    await steps.close(`${label}.round`);
    const visibility = await steps.group(`${label}.lifecycle`, () => lifecycle(selected.executable, origin, steps));
    console.log(JSON.stringify({ delivery: label, visibility }));
    browser = await steps.launch(selected.executable, label);
    const result = await steps.group(`${label}.acceptance`, () => acceptance(browser, origin, seed, 'release', delivery, requested, checks));
    assert.equal(result.failures.length, 0, JSON.stringify(result.failures));
    assert.deepEqual(result.refusals, development.refusals, `development and ${label} delivery refusals show the same sentence`);
    assert.deepEqual(result.messages, development.messages, `development and ${label} delivery message replies match`);
    const bytes = JSON.parse(await readFile(`${delivery}/bytes.json`, 'utf8')), version = browser.version();
    await steps.close(label);
    await checkStore(label, flags, result);
    // The sounding page, on the same toolchain: what a game with sound is heard to do.
    await run([process.execPath, 'game/web/build.mjs', '--game', 'sounding', ...flags], join(directory, 'sounding'));
    browser = await steps.launch(selected.executable, `${label}.sound`);
    const sound = await steps.group(`${label}.sound`, () => heardChecks(browser, origin, requested));
    console.log(JSON.stringify({ delivery: label, sound: sound.results }));
    assert(sound.results.every(r => r.status === 'PASS'), JSON.stringify(sound.results.filter(r => r.status !== 'PASS')));
    await steps.close(`${label}.sound`);
    await run([process.execPath, 'game/web/build.mjs', '--game', 'host-count', ...flags], join(directory, 'bridge'));
    browser = await steps.launch(selected.executable, `${label}.bridge`);
    const bridgePage = await browser.newPage();
    const messages = JSON.parse(await readFile('game/web/messages.json', 'utf8'));
    const bridge = await steps.group(`${label}.bridge`, () => ownedCases({ page: bridgePage, origin }, messages, 'bridge'));
    await bridgePage.close(); await steps.close(`${label}.bridge`);
    console.log(JSON.stringify({ delivery: label, bridge }));
    await run([process.execPath, 'game/web/build.mjs', '--game', 'look-rows', '--development', '--check', ...flags], join(directory, 'looks'));
    const looksBrowser = await steps.launch(selected.executable, `${label}.looks`);
    const diagnostics = { browser: looksBrowser, page: await looksBrowser.newPage(), origin: `${origin}/looks` };
    const looks = await steps.group(`${label}.looks`, () => ownedCases(diagnostics, messages, 'looks'));
    const commands = await steps.group(`${label}.development`, () => ownedCases(diagnostics, messages, 'development'));
    const frames = await steps.group(`${label}.frames`, () => ownedCases(diagnostics, messages, 'frames'));
    await diagnostics.page.close(); await steps.close(`${label}.looks`);
    assertMessagesRun(messages, { '': Object.keys(result.messages), sound: Object.keys(sound.record.messages ?? {}), bridge: Object.keys(bridge), looks: Object.keys(looks), development: Object.keys(commands), frames: Object.keys(frames) }, Object.keys(RUN_BY_A_GAME));
    const heard = JSON.parse(await readFile(join(directory, 'sounding', 'bytes.json'), 'utf8'));
    const soundBytes = { files: heard.files, total: heard.total, adds: { raw: heard.total.raw - bytes.total.raw, gzip: heard.total.gzip - bytes.total.gzip, brotli: heard.total.brotli - bytes.total.brotli }, mixer: heard.mixer };
    return { result, start, fixes, round, visibility, bytes, version, sound: { ...sound.record, bytes: soundBytes }, elapsedMs: Math.round(performance.now() - begin) };
  };
  const nightly = await runDelivery('release', ['--check', ...(seed ? ['--seed', seed] : [])]);
  const stableRun = await runDelivery('stable', ['--toolchain', 'stable', '--check', ...(seed ? ['--seed', seed] : [])]);
  const stable = { ...stableRun.result, start: stableRun.start, fixes: stableRun.fixes, round: stableRun.round, visibility: stableRun.visibility, bytes: stableRun.bytes, sound: stableRun.sound, elapsedMs: stableRun.elapsedMs };
  report = { status: (nightly.result.failures.length || stableRun.result.failures.length) ? 'FAIL' : 'PASS', seed, browser: nightly.version, development: { checks: development.checks, failures: development.failures }, ...nightly.result, start: nightly.start, fixes: nightly.fixes, round: nightly.round, visibility: nightly.visibility, bytes: nightly.bytes, sound: nightly.sound, nightlyMs: nightly.elapsedMs, stable };
  assertDeliveryReportComplete(report);
  if (record) await writeFile('game/web/measurements.json', JSON.stringify(report, null, 2) + '\n');
  console.log(JSON.stringify(report));
  assert.equal(report.status, 'PASS', 'game browser acceptance');
});
reportCleanup(outcome);
console.log(JSON.stringify({ elapsedMs: Math.round(performance.now() - started) }));
process.exit(outcome.status);
