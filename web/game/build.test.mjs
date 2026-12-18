import { expect, test } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { contractWebApp } from './build.mjs';
import { devicePage, element } from '../../game/web/tests/device-harness.mjs';
import { extractHudJson as gardenHud } from '../../apps/plant-life/web/world-bridge.mjs';
import { extractHudJson as swarmHud } from '../../apps/vector-swarm/web/world-bridge.mjs';
import * as garden from '../../apps/plant-life/web/build.mjs';
import * as swarm from '../../apps/vector-swarm/web/build.mjs';

const read = path => readFileSync(path, 'utf8');
const writeJson = (path, value) => writeFileSync(path, JSON.stringify(value));

test('the declared CLI is the only source of the game publisher', () => {
  const saved = process.env.EXACT_TEST_TOOLS;
  try {
    process.env.EXACT_TEST_TOOLS = JSON.stringify({ CARGO_BIN_EXE_exact: process.execPath });
    expect(garden.resolveExactCommand()).toEqual([process.execPath]);
    process.env.EXACT_TEST_TOOLS = '{}';
    expect(() => swarm.resolveExactCommand()).toThrow('tool exact is not declared');
  } finally {
    if (saved === undefined) delete process.env.EXACT_TEST_TOOLS;
    else process.env.EXACT_TEST_TOOLS = saved;
  }
});

test('both app entry points select the checked Contract page and retain their CLI defaults', () => {
  for (const [entry, app, port] of [[garden, 'plant-life', 8088], [swarm, 'vector-swarm', 8089]]) {
    expect(entry.buildPlan(entry.parseBuildArgs([])).wasmCommand.slice(1))
      .toEqual(['game/web/build.mjs', '--game', `${app}-contract-web`]);
    const config = entry.parseBuildArgs(['--check']);
    expect(config.port).toBe(port);
    expect(config.out).toEndWith(`/target/${app}-web-dist`);
    const plan = entry.buildPlan(config, { stageDir: 'ui', worldStageDir: 'wasm', exactCommand: ['exact'] });
    expect(plan.uiCommand).toEqual(['exact', '--static-web', 'build', `apps/${app}`, '--out', 'ui']);
    expect(plan.wasmCommand.slice(1)).toEqual(['game/web/build.mjs', '--game', `${app}-contract-web`, '--check']);
    expect(plan.wasmEnv).toEqual({ GAME_WEB_DIST: 'wasm' });
    const dev = entry.buildPlan(entry.parseBuildArgs(['--development', '--toolchain', 'stable']));
    expect(dev.uiCommand).toContain('--dev');
    expect(dev.wasmCommand.slice(4)).toEqual(['--development', '--toolchain', 'stable']);
  }
});

test('the app adapters preserve their command topics and flat HUD input', async () => {
  for (const [entry, extract, topic, hud, wrong] of [
    [garden, gardenHud, 'plant-life.say', { coins: 8 }, { wave: 2 }],
    [swarm, swarmHud, 'vector-swarm.say', { wave: 2 }, { coins: 8 }],
  ]) {
    expect(extract(hud)).toBe(JSON.stringify(hud));
    expect(extract(wrong)).toBeNull();
    const sent = [];
    const mount = entry.createHostMount(() => ({ send: (...args) => sent.push(args) }));
    const handle = mount({});
    expect(await handle.ready).toBe(true);
    expect(handle.post('jump')).toBe(true);
    expect(sent).toEqual([[topic, 'jump']]);
    handle.close();
  }
});

test('a keyed game keeps held actions across HUD controls and releases them on focus loss', async () => {
  const body = element('body');
  let keyTarget;
  const mount = garden.createLazyMount(() => ({
    mount(canvas, options) {
      keyTarget = options.keyTarget;
      return { ready: true, close() {} };
    },
  }));
  const handle = mount({ ownerDocument: { body } });
  expect(await handle.ready).toBe(true);
  const page = await devicePage({ devices: false, bridge: true, keyTarget: () => keyTarget });
  const actions = () => page.sent.filter(m => m.type === 'input').map(m => m.kind.name);
  try {
    await page.game.press('act');
    body.dispatch('focusout', { relatedTarget: element('button', body) });
    expect(actions()).toEqual(['Pressed']);
    body.dispatch('focusout', { relatedTarget: null });
    expect(actions()).toEqual(['Pressed', 'Released']);
  } finally {
    await page.game.close();
    handle.close();
  }
});

test('a third app needs only a world declaration and an embedded page', async () => {
  const root = mkdtempSync(join(tmpdir(), 'game-hud-'));
  try {
    const app = join(root, 'weather-station');
    mkdirSync(app);
    const manifest = join(app, 'app.json');
    const page = {
      package: 'weather-engine-contract-web', name: 'forecast', keys: {}, assets: 'art',
      embed: { command: 'change.wind' }, check: { example: 'probes', wasm: 'probes.wasm' },
    };
    const open = (pages = { forecast: page }) => contractWebApp(app, { pages });
    for (const worlds of [{}, { '': 'weather-engine' }, { 'sky-view': 'weather-engine', sea: 'tides' }, { 'sky-view': '' }]) {
      writeJson(manifest, { worlds });
      expect(() => open()).toThrow(/worlds/);
    }
    writeJson(manifest, { app: { name: 'Weather Station' }, worlds: { 'sky-view': 'weather-engine' } });
    expect(() => open({})).toThrow(/weather-engine-contract-web/);
    expect(() => open({ forecast: { ...page, embed: {} } })).toThrow(/command/);
    expect(() => open({ forecast: page, other: { ...page, name: 'other' } })).toThrow(/weather-engine-contract-web/);

    const build = open();
    const out = join(root, 'release');
    const config = build.parseBuildArgs(['--out', out, '--check']);
    const run = (cmd, { env }) => {
      if (!env) {
        expect(cmd).toContain(app);
        const ui = cmd[cmd.indexOf('--out') + 1];
        mkdirSync(ui);
        writeFileSync(join(ui, 'index.html'), '<body><canvas data-exact-world="sky-view"></canvas></body>');
      } else {
        expect(cmd.slice(-3)).toEqual(['--game', 'forecast', '--check']);
        const world = env.GAME_WEB_DIST;
        mkdirSync(join(world, 'check'));
        writeFileSync(join(world, 'check', page.check.wasm), 'probe');
        mkdirSync(join(world, 'assets'));
        writeFileSync(join(world, 'assets/catalogue'), 'baked');
        writeFileSync(join(world, 'assets/facts'), 'facts');
        writeFileSync(join(world, 'host2.mjs'), 'export {};');
        writeFileSync(join(world, 'fixture.wasm'), 'wasm');
        writeFileSync(join(world, 'host.mjs'), 'export {};');
        writeFileSync(join(world, 'worker.mjs'), 'export {};');
        writeFileSync(join(world, 'embed.mjs'), `export function open(canvas, { onPublish }) {
          onPublish('hud_json', '{"wind":3}');
          return { send: (...args) => canvas.push(args) };
        }`);
        writeJson(join(world, 'bridge.json'), {
          command: 'change.wind', publications: { hud_json: { plain: { type: 'string' } } },
          files: ['assets/catalogue', 'assets/facts', 'host2.mjs', 'fixture.wasm', 'host.mjs', 'worker.mjs', 'embed.mjs', 'bridge.json'],
        });
        writeJson(join(world, 'bytes.json'), {
          game: 'forecast', directory: Bun.hash(world).toString(16), profile: 'release', optimizer: 'wasm-opt',
        });
      }
      return { exitCode: 0 };
    };
    build.buildWebApp(config, { run });
    const world = join(out, 'world');
    const bytes = read(join(world, 'bytes.json'));
    expect(existsSync(join(world, 'check'))).toBe(false);
    mkdirSync(join(world, 'check'));
    expect(() => build.verifyWorldDist(world)).toThrow(/development artifact "check"/);
    rmSync(join(world, 'check'), { recursive: true });
    expect(read(join(world, 'assets/catalogue'))).toBe('baked');
    expect(read(join(out, 'index.html')).match(/world-boot\.mjs/g)).toHaveLength(1);
    build.buildWebApp(config, { run });
    expect(read(join(world, 'bytes.json'))).toBe(bytes);

    const sent = [], received = [];
    const previous = { document: globalThis.document, exact: globalThis.exact };
    try {
      globalThis.document = { body: {} };
      const exact = globalThis.exact = {
        views: new Map([[9, sent]]),
        pendingSurfaces: [{ name: 'sky-view', id: 9 }],
        pendingPosts: [{ name: 'sky-view', text: 'gust' }],
        surfaceRecord: (name, json) => received.push([name, json]),
      };
      await import(join(out, 'world-boot.mjs'));
      await exact.gpu.settled();
      expect(received).toEqual([['sky-view', '{"wind":3}']]);
      expect(sent).toEqual([['change.wind', 'gust']]);
      exact.gpu.destroy(9);
      expect(received.at(-1)).toEqual(['sky-view', null]);
    } finally {
      Object.assign(globalThis, previous);
    }

    for (const kind of ['UI', 'WASM']) {
      const fail = (cmd, opts) => (opts.env ? 'WASM' : 'UI') === kind ? { exitCode: 7 } : run(cmd, opts);
      expect(() => build.buildWebApp(config, { run: fail })).toThrow(`${kind} build failed with exit code 7`);
      expect(read(join(world, 'bytes.json'))).toBe(bytes);
    }
    const mixed = (cmd, opts) => {
      const result = run(cmd, opts);
      if (!opts.env) writeJson(join(cmd[cmd.indexOf('--out') + 1], 'provenance.json'), {});
      return result;
    };
    expect(() => build.buildWebApp(config, { run: mixed })).toThrow(/provenance.json/);
    expect(existsSync(join(out, 'provenance.json'))).toBe(false);
    expect(read(join(world, 'bytes.json'))).toBe(bytes);

    const occupied = join(root, 'occupied');
    mkdirSync(occupied);
    writeFileSync(join(occupied, 'source'), 'keep');
    expect(() => build.buildWebApp({ ...config, out: occupied }, { run })).toThrow(/--out/);
    expect(read(join(occupied, 'source'))).toBe('keep');

    for (const [file, replacement, reason] of [
      ['assets/catalogue', null, /catalogue/],
      ['bytes.json', bytes.replace('forecast', 'other'), /forecast/],
      ['bridge.json', read(join(world, 'bridge.json')).replace('string', 'number'), /hud_json/],
      ['host2.mjs', 'const h = { development: (topic, bytes) => {} };', /development hook/],
    ]) {
      const corrupt = (cmd, opts) => {
        const result = run(cmd, opts);
        if (opts.env) {
          const path = join(opts.env.GAME_WEB_DIST, file);
          if (replacement === null) rmSync(path);
          else writeFileSync(path, replacement);
        }
        return result;
      };
      expect(() => build.buildWebApp(config, { run: corrupt })).toThrow(reason);
      expect(read(join(world, 'bytes.json'))).toBe(bytes);
      expect(read(join(world, 'assets/catalogue'))).toBe('baked');
    }
    expect(existsSync(join(app, 'web'))).toBe(false);
    expect(readdirSync(root).sort()).toEqual(['occupied', 'release', 'weather-station']);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
