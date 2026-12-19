// Real-browser Playwright end-to-end check for web `game dev` whole-instance reload
// (LLP 1183.009 O6–O15; LLP 1229 D4 Slices 3 & 4).
// Drives real compiled `exact-game-starter-2d` wasm32 in headless Chromium over
// `startWebReloadServer` + `web-shell.mjs` + `web-worker.mjs` + `gpu/ring/ring.mjs`.
import { assertBunVersion } from '../../web/bun-pin.mjs';
assertBunVersion();
// Everything else is loaded after the guard: an older Bun does no work.
const { default: assert } = await import('node:assert/strict');
const { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } = await import('node:fs');
const { tmpdir } = await import('node:os');
const { join, resolve } = await import('node:path');
const { chromium: playwrightChromium } = await import('playwright-core');
const { chromium: selectChromium, chromiumSandboxArgs } = await import(
  '../../../tools/browser/launch.mjs'
);
const { cargoArtifact } = await import('../../scripts/artifact.mjs');
const { startWebReloadServer } = await import('../loop.mjs');
const { copyGenerationArtifacts } = await import('../snapshot.mjs');

const ENGINE = resolve(import.meta.dir, '../../..');
const STARTER_DIR = join(ENGINE, 'game/starter/2d');

async function buildStarterWasmAndSchema() {
  const wasmPath = await cargoArtifact(
    [
      'build',
      '--manifest-path',
      join(ENGINE, 'game/Cargo.toml'),
      '-p',
      'exact-game-starter-2d',
      '--target',
      'wasm32-unknown-unknown',
      '--lib',
      '--quiet',
    ],
    { name: 'exact_game_starter_2d', kind: 'cdylib', extension: 'wasm' },
    { cwd: ENGINE },
  );
  assert(existsSync(wasmPath), `starter wasm artifact missing at ${wasmPath}`);

  const schemaRun = Bun.spawnSync(
    [
      'cargo',
      'run',
      '--manifest-path',
      join(ENGINE, 'game/Cargo.toml'),
      '-p',
      'exact-game-starter-2d',
      '--example',
      'schema',
      '--quiet',
    ],
    { cwd: ENGINE, stdout: 'pipe', stderr: 'pipe' },
  );
  assert.equal(schemaRun.exitCode, 0, `schema generator failed: ${schemaRun.stderr.toString()}`);
  return { wasmPath, schemaSource: schemaRun.stdout.toString() };
}

const startedAt = performance.now();
const selected = selectChromium({ needs: ['gpu'] });
assert(!selected.unavailable, `Chromium unavailable for browser reload check: ${selected.unavailable}`);

const { wasmPath, schemaSource } = await buildStarterWasmAndSchema();
const cacheRoot = mkdtempSync(join(tmpdir(), 'exact-web-reload-browser-'));
let server = null;
let browser = null;

try {
  // Stage immutable generation 1 and generation 2 artifacts + W1 seeded broken gen 3.
  for (const gen of [1, 2]) {
    const genDir = join(cacheRoot, 'gen', String(gen));
    copyGenerationArtifacts([{ from: wasmPath, to: 'fixture.wasm' }], genDir);
    writeFileSync(join(genDir, 'schema.mjs'), schemaSource);
  }
  const gen3Dir = join(cacheRoot, 'gen', '3');
  mkdirSync(gen3Dir, { recursive: true });
  writeFileSync(join(gen3Dir, 'fixture.wasm'), Buffer.from([0x00, 0x00, 0x00, 0x00]));
  writeFileSync(join(gen3Dir, 'schema.mjs'), schemaSource);

  const game = {
    dir: STARTER_DIR,
    own: false,
    engine: ENGINE,
    name: 'exact-game-starter-2d',
  };
  server = startWebReloadServer({
    game,
    cacheRoot,
    port: 0,
    keyMap: { ArrowLeft: 'left', KeyA: 'left', ArrowRight: 'right', KeyD: 'right' },
    defaultArgs: { paused: false, stride: 4 },
    tuneHandler: req =>
      new URL(req.url).pathname === '/tune/status'
        ? Response.json({ ok: true, tune: 'alive' })
        : null,
  });

  // Pre-broadcast gen 1 so EventSource delivers it immediately on page connect.
  server.broadcast('generation', {
    gen: 1,
    wasmUrl: '/gen/1/fixture.wasm',
    schemaUrl: '/gen/1/schema.mjs',
  });

  browser = await playwrightChromium.launch({
    headless: true,
    executablePath: selected.executable,
    chromiumSandbox: !chromiumSandboxArgs().length,
    args: ['--headless=new', ...chromiumSandboxArgs()],
  });
  const context = await browser.newContext({ viewport: { width: 800, height: 600 } });
  const page = await context.newPage();

  // Observe messages at the worker boundary without changing the game or its input.
  await context.addInitScript(() => {
    window.inputs = [];
    const send = Worker.prototype.postMessage;
    Worker.prototype.postMessage = function (record, ...rest) {
      if (record?.op === 'input') window.inputs.push(record.payload.kind);
      if (record?.op === 'hold' && window.releaseDuringHold) {
        document.dispatchEvent(new KeyboardEvent('keyup', { code: 'KeyD', bubbles: true }));
      }
      if (record?.op === 'hold' && window.poisoned) throw new Error('old worker cannot save');
      return send.call(this, record, ...rest);
    };
  });
  const pageErrors = [];
  const consoleErrors = [];
  page.on('pageerror', err => pageErrors.push(String(err)));
  page.on('console', msg => {
    if (msg.type() === 'error') consoleErrors.push(msg.text());
  });

  await page.goto(`${server.url}/`, { waitUntil: 'domcontentloaded' });

  // 1. Generation 1 starts in its worker over a stacked presentation canvas.
  await page.waitForFunction(
    () => Boolean(window.__exactReload?.events?.some(e => e.gen === 1)),
    null,
    { timeout: 15_000 },
  );
  const gen1Event = await page.evaluate(() => window.__exactReload.events.find(e => e.gen === 1));
  assert.equal(gen1Event.ok, true);
  assert.equal(gen1Event.outcome, 'started');
  assert.equal(gen1Event.tick, 0);

  const dom1 = await page.evaluate(() => {
    const wrapper = document.querySelector('[data-exact-reload-wrapper]');
    const canvases = [...wrapper.querySelectorAll('canvas')];
    const gen1Canvas = wrapper.querySelector('canvas[data-exact-reload-gen="1"]');
    return {
      canvasCount: canvases.length,
      authorUntagged: !canvases[0].dataset.exactReloadGen,
      gen1Visible: gen1Canvas?.style.visibility === 'visible',
      statusText: document.querySelector('[data-exact-reload-status]')?.textContent ?? '',
    };
  });
  assert.equal(dom1.canvasCount, 2);
  assert.equal(dom1.authorUntagged, true);
  assert.equal(dom1.gen1Visible, true);
  assert(dom1.statusText.includes('gen 1 started'), dom1.statusText);

  assert.match(await page.locator('#status').textContent(), /Focus the canvas/);
  const same = await page.evaluate(async () => {
    const { open } = await import('/host.mjs');
    return await window.game === await open(document.querySelector('canvas'));
  });
  assert.equal(same, true);
  const box = await page.locator('canvas').first().boundingBox();
  await page.mouse.move(box.x + 10, box.y + 20);
  await page.mouse.down();
  await page.mouse.move(box.x + 64, box.y + 72);
  await page.mouse.up();
  const contacts = await page.evaluate(() => window.inputs.filter(kind => kind.name === 'Pointer'));
  assert.deepEqual(contacts.slice(-3).map(kind => kind[0].phase.name), ['Down', 'Move', 'Up']);
  assert.deepEqual(contacts.at(-1)[0].position, [64 * 64, 72 * 64]);
  assert.deepEqual(contacts.at(-1)[0].view_size, [box.width * 64, box.height * 64]);

  // 2. Focus author canvas, send real keyboard input, and verify real ticks advance.
  await page.locator('[data-exact-reload-wrapper] > canvas:first-of-type').focus();
  // A plain page can suppress browser scrolling without swallowing its game key.
  await page.evaluate(() => document.addEventListener('keydown', event => event.preventDefault(),
    { capture: true, once: true }));
  await page.keyboard.down('ArrowRight');
  assert.deepEqual(await page.evaluate(() => window.inputs.at(-1)), { name: 'Pressed', 0: 'right' });
  let beforeReload = null;
  const deadline = Date.now() + 5_000;
  while (Date.now() < deadline) {
    beforeReload = await page.evaluate(() => window.__exactReload.status());
    if (beforeReload && beforeReload.tick >= 4) break;
    await Bun.sleep(25);
  }
  await page.keyboard.up('ArrowRight');
  beforeReload = await page.evaluate(() => window.__exactReload.status());
  assert.equal(beforeReload.generation, 1);
  assert(beforeReload.tick >= 4, `expected tick >= 4, got ${beforeReload.tick}`);
  assert.notEqual(beforeReload.hash, gen1Event.hash);

  // 3. Broadcast generation 2 over SSE and verify zero-blank stacked canvas swap + state carry.
  server.broadcast('generation', {
    gen: 2,
    digest: 'second source snapshot',
    wasmUrl: '/gen/2/fixture.wasm',
    schemaUrl: '/gen/2/schema.mjs',
  });
  await page.waitForFunction(
    () => Boolean(window.__exactReload?.events?.some(e => e.gen === 2)),
    null,
    { timeout: 15_000 },
  );
  const gen2Event = await page.evaluate(() => window.__exactReload.events.find(e => e.gen === 2));
  assert.equal(gen2Event.ok, true);
  assert.equal(gen2Event.outcome, 'continued');
  assert(gen2Event.tick >= beforeReload.tick);
  assert(gen2Event.holdMs < 2_000, `hold exceeded budget: ${gen2Event.holdMs} ms`);
  if (gen2Event.surface) {
    assert.equal(gen2Event.drawn, true);
    assert(gen2Event.frameBytes > 0, 'expected non-empty WebGPU frame bytes');
  }

  const dom2 = await page.evaluate(() => {
    const wrapper = document.querySelector('[data-exact-reload-wrapper]');
    return {
      canvasCount: wrapper.querySelectorAll('canvas').length,
      hasGen1: Boolean(wrapper.querySelector('canvas[data-exact-reload-gen="1"]')),
      gen2Visible:
        wrapper.querySelector('canvas[data-exact-reload-gen="2"]')?.style.visibility === 'visible',
    };
  });
  assert.equal(dom2.canvasCount, 2);
  assert.equal(dom2.hasGen1, false);
  assert.equal(dom2.gen2Visible, true);

  // 4. W1 seeded failure: broken gen 3 Wasm fails closed at warm and keeps gen 2 alive.
  server.broadcast('generation', {
    gen: 3,
    wasmUrl: '/gen/3/fixture.wasm',
    schemaUrl: '/gen/3/schema.mjs',
  });
  await page.waitForFunction(
    () => Boolean(window.__exactReload?.events?.some(e => e.gen === 3)),
    null,
    { timeout: 10_000 },
  );
  const gen3Event = await page.evaluate(() => window.__exactReload.events.find(e => e.gen === 3));
  assert.equal(gen3Event.ok, false);
  assert.equal(gen3Event.stage, 'warm');
  const afterBroken = await page.evaluate(() => window.__exactReload.status());
  assert.equal(afterBroken.generation, 2);
  assert(afterBroken.tick >= gen2Event.tick);

  // Reverting the broken source to the live inputs must preserve the rollback save from gen 1.
  const reverted = await page.evaluate(() => window.__exactReload.applyGeneration({
    gen: 4,
    digest: 'second source snapshot',
    wasmUrl: '/gen/2/fixture.wasm',
    schemaUrl: '/gen/2/schema.mjs',
  }));
  assert.equal(reverted.outcome, 'unchanged');
  assert.equal(await page.evaluate(() => window.__exactReload.activeGen()), 2);

  // 5. `back` (O11/O15): roll back immediately to kept gen 1 at its carried tick without rebuild.
  const rolled = await page.evaluate(() => window.__exactReload.back());
  assert.equal(rolled.ok, true);
  assert.equal(rolled.outcome, 'rolled-back');
  assert.equal(rolled.gen, 1);
  assert.equal(rolled.tick, gen2Event.tick);
  assert.equal(rolled.hash, gen2Event.hash);

  // 6. `restart` (O15): start a fresh tick-0 world under the active generation.
  const restarted = await page.evaluate(() => window.__exactReload.restart());
  assert.equal(restarted.ok, true);
  assert.equal(restarted.outcome, 'restarted');
  assert.equal(restarted.tick, 0);
  assert.equal(restarted.hash, gen1Event.hash);

  // Give the same game a page button for its right action. An alias and a
  // button hold one action between them, even across the change of worker.
  writeFileSync(join(cacheRoot, 'gen/2/buttons.mjs'), schemaSource + '\nexport const actions = ["right"];\n');
  const buttons = await page.evaluate(() => window.__exactReload.applyGeneration({
    gen: 5,
    wasmUrl: '/gen/2/fixture.wasm',
    schemaUrl: '/gen/2/buttons.mjs',
  }));
  assert.equal(buttons.ok, true);
  await page.evaluate(async () => {
    window.inputs.length = 0;
    await (await window.game).press('right');
  });
  await page.keyboard.down('KeyD');
  await page.evaluate(async () => (await window.game).release('right'));
  assert.deepEqual(await page.evaluate(() => window.inputs), [{ name: 'Pressed', 0: 'right' }]);
  await page.keyboard.up('KeyD');
  assert.deepEqual(await page.evaluate(() => window.inputs.at(-1)), { name: 'Released', 0: 'right' });
  assert.ok(await page.evaluate(async () => (await (await window.game).state()).hash));

  // Losing focus cancels a contact once. A late pointer up must not finish it.
  await page.mouse.down();
  await page.evaluate(() => document.querySelector('canvas').blur());
  await page.mouse.up();
  assert.deepEqual(await page.evaluate(() => window.inputs
    .filter(input => input.name === 'Pointer').map(input => input[0].phase.name)), ['Down', 'Cancel']);

  // Rust cancels the old contact on adopt. The page must not release it
  // again, or keep a button down when its declaration goes away and returns.
  await page.mouse.down();
  await page.evaluate(async () => {
    window.inputs.length = 0;
    await (await window.game).press('right');
  });
  const plain = await page.evaluate(() => window.__exactReload.applyGeneration({
    gen: 6,
    wasmUrl: '/gen/2/fixture.wasm',
    schemaUrl: '/gen/2/schema.mjs',
  }));
  assert.equal(plain.ok, true);
  await page.mouse.up();
  await page.evaluate(async () => (await window.game).release('right'));
  assert.deepEqual(await page.evaluate(() => window.inputs),
    [{ name: 'Pressed', 0: 'right' }, { name: 'Released', 0: 'right' }]);
  assert.equal((await page.evaluate(() => window.__exactReload.back())).ok, true);
  await page.evaluate(async () => {
    window.inputs.length = 0;
    await (await window.game).press('right');
    await (await window.game).release('right');
  });
  assert.deepEqual(await page.evaluate(() => window.inputs.map(input => input.name)), ['Pressed', 'Released']);

  // A broken current worker must never be needed to start the kept one.
  await page.evaluate(() => { window.poisoned = true; });
  assert.equal((await page.evaluate(() => window.__exactReload.back())).ok, true);

  // Startup may wait for load. A fallback must not claim the canvas first.
  server.broadcast('generation', {
    gen: 1,
    wasmUrl: '/gen/1/fixture.wasm',
    schemaUrl: '/gen/1/schema.mjs',
  });
  const delayed = await context.newPage();
  await delayed.route(server.url + '/', async route => {
    const response = await route.fetch();
    const html = (await response.text())
      .replace('window.game = open(', "window.addEventListener('load', () => { document.querySelector('canvas').focus(); window.game = open(")
      .replace('{ onError:', '{ keyTarget: document, onError:')
      .replace('throw error; });', 'throw error; }); });');
    await route.fulfill({ response, body: html });
  });
  await delayed.goto(server.url + '/');
  await delayed.waitForFunction(() => window.__exactReload?.activeGen());
  assert.equal(await delayed.evaluate(() => document.activeElement.tagName), 'CANVAS');
  await delayed.locator('canvas').first().blur();
  const change = code => delayed.evaluate(async buttons => window.__exactReload.applyGeneration({
    gen: buttons ? 5 : 6,
    wasmUrl: '/gen/2/fixture.wasm',
    schemaUrl: buttons ? '/gen/2/buttons.mjs' : '/gen/2/schema.mjs',
  }), code);
  assert.equal((await change(true)).ok, true);
  await delayed.keyboard.down('KeyD');
  assert.deepEqual(await delayed.evaluate(() => window.inputs.map(input => input.name)), ['Pressed']);
  await delayed.evaluate(async () => {
    await (await window.game).press('right');
    window.releaseDuringHold = true;
  });
  assert.equal((await change(false)).ok, true);
  assert.deepEqual(await delayed.evaluate(() => window.inputs.map(input => input.name)), ['Pressed', 'Released']);
  await delayed.keyboard.up('KeyD');
  await delayed.keyboard.press('KeyD');
  assert.deepEqual(await delayed.evaluate(() => window.inputs.map(input => input.name)),
    ['Pressed', 'Released', 'Pressed', 'Released']);
  // Finishing on pointer-up can close the session before the worker replies.
  await delayed.evaluate(async () => {
    const game = await window.game;
    document.addEventListener('pointerup', () => {
      game.close();
      document.querySelector('#status').textContent = 'Finished';
    }, { once: true });
  });
  await delayed.locator('canvas').first().click();
  assert.equal(await delayed.locator('#status').textContent(), 'Finished');
  await delayed.close();

  // 7. Verify `/tune/` route coexists on the same loopback dev server.
  const tune = await page.evaluate(async () => (await fetch('/tune/status')).json());
  assert.deepEqual(tune, { ok: true, tune: 'alive' });

  const sent = await page.evaluate(() => {
    window.__exactReload.close();
    return window.inputs.length;
  });
  await page.mouse.click(box.x + 20, box.y + 20);
  assert.equal(await page.evaluate(() => window.inputs.length), sent);
  // A bad first module reports through the authored handler. Its replacement
  // must still be able to complete the page's original open promise.
  server.broadcast('generation', {
    gen: 3, wasmUrl: '/gen/3/fixture.wasm', schemaUrl: '/gen/3/schema.mjs',
  });
  const retry = await context.newPage();
  const pageFiles = label => new Map([
    ['web/app.mjs', "import './extra.js';"],
    ['web/extra.js', `document.title = '${label}';`],
  ]);
  server.setPage(pageFiles('First'));
  await retry.route(server.url + '/', async route => {
    const response = await route.fetch();
    const body = await response.text() + '<script type="module" src="./web/app.mjs"></script>';
    await route.fulfill({ response, body });
  });
  await retry.goto(server.url + '/');
  await retry.waitForFunction(() => window.__exactReload?.events.length);
  assert.match(await retry.locator('#status').textContent(), /abandoned/);
  // Keep the mapped key and drag still held when a build finally starts.
  const target = retry.locator('canvas').first();
  await target.focus();
  await retry.keyboard.press('ArrowLeft');
  await retry.evaluate(() => {
    window.addEventListener('keydown', e => { window.prevented = e.defaultPrevented; }, { once: true });
  });
  await retry.keyboard.down('ArrowRight');
  assert.equal(await retry.evaluate(() => window.prevented), true);
  const start = await target.boundingBox();
  await retry.mouse.move(start.x + 30, start.y + 30);
  await retry.mouse.down();
  await retry.mouse.move(start.x + 60, start.y + 30);
  assert.deepEqual(await retry.evaluate(() => window.inputs), []);
  server.broadcast('generation', {
    gen: 2, pageDigest: 'first', wasmUrl: '/gen/2/fixture.wasm', schemaUrl: '/gen/2/schema.mjs',
  });
  await retry.waitForFunction(() => window.__exactReload?.activeGen() === 2);
  assert.match(await retry.locator('#status').textContent(), /Focus the canvas/);
  await retry.mouse.up();
  await retry.keyboard.up('ArrowRight');
  assert.deepEqual(await retry.evaluate(() => window.inputs.map(input =>
    input.name === 'Pointer' ? input[0].phase.name : [input.name, input[0]])),
    [['Pressed', 'right'], 'Down', 'Up', ['Released', 'right']]);

  // A worker swap alone leaves the nested import cached in the old document.
  assert.equal(await retry.title(), 'First');
  await retry.evaluate(() => history.replaceState({ level: 7 }, ''));
  const before = await retry.evaluate(() => window.__exactReload.status());
  server.setPage(pageFiles('Second'));
  server.broadcast('generation', {
    gen: 7, digest: 'edit', pageDigest: 'second', wasmUrl: '/gen/2/fixture.wasm', schemaUrl: '/gen/2/schema.mjs',
  });
  await retry.waitForFunction(() => document.title === 'Second' && window.__exactReload?.activeGen() === 7);
  const resumed = await retry.evaluate(() => window.__exactReload.events.at(-1));
  assert.equal(resumed.outcome, 'continued');
  assert.ok(resumed.tick >= before.tick);
  assert.deepEqual(await retry.evaluate(() => history.state), { level: 7 });
  await retry.close();
  assert.deepEqual(pageErrors, []);
  assert.deepEqual(consoleErrors, []);

  console.log(
    JSON.stringify({
      status: 'PASS',
      surface: gen2Event.surface,
      gen2HoldMs: gen2Event.holdMs,
      gen2FrameBytes: gen2Event.frameBytes,
      elapsedMs: Math.round(performance.now() - startedAt),
    }),
  );
} finally {
  await browser?.close().catch(() => {});
  server?.stop();
  rmSync(cacheRoot, { recursive: true, force: true });
}
