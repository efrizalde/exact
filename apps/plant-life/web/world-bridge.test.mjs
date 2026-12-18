import { describe, expect, test } from 'bun:test';
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { attachWorldBridge, extractHudJson } from './world-bridge.mjs';
import {
  buildPlan,
  buildWebApp,
  createHostMount,
  createLazyMount,
  parseBuildArgs,
  resolveExactCommand,
  verifyWorldDist,
} from './build.mjs';

const ROOT = resolve(import.meta.dir, '../../..');

function writeFakeWorldDist(dir, { development = false, corruptBridge = false } = {}) {
  mkdirSync(dir, { recursive: true });
  writeFileSync(
    join(dir, 'embed.mjs'),
    development
      ? 'export function mount() { const development = (topic, bytes) => {}; return {}; }\n'
      : 'export function mount() { return { ready: Promise.resolve(true), post: () => true, close() {} }; }\n',
  );
  writeFileSync(
    join(dir, 'host.mjs'),
    development
      ? 'export const host = { development: (topic, bytes) => ({ topic, bytes }) };\n'
      : 'export function open() {}\n',
  );
  writeFileSync(join(dir, 'worker.mjs'), 'export {};\n');
  mkdirSync(join(dir, 'assets'));
  writeFileSync(join(dir, 'assets/catalogue'), 'bake');
  writeFileSync(join(dir, 'assets/facts'), 'facts');
  writeFileSync(join(dir, 'fixture.wasm'), new Uint8Array([0x00, 0x61, 0x73, 0x6d]));
  writeFileSync(
    join(dir, 'bridge.json'),
    JSON.stringify(
      corruptBridge
        ? { command: 'wrong.topic', publications: {} }
        : {
            command: 'plant-life.say',
            files: ['assets/catalogue', 'assets/facts'],
            publications: { hud_json: { plain: { type: 'string' }, maxEncodedBytes: 65004 } },
          },
    ),
  );
  writeFileSync(
    join(dir, 'bytes.json'),
    JSON.stringify({
      game: 'plant-life-contract-web',
      profile: development ? 'debug' : 'release',
      optimizer: development ? null : 'wasm-opt 125',
    }),
  );
  if (development) {
    writeFileSync(join(dir, 'protocol.mjs'), 'export {};\n');
  }
}

describe('Plant Life Web single-source world bridge (LLP 1225.003, LLP 1241 D2)', () => {
  test('builds apps/plant-life/app.contract on exact-static-web and wires exactSurface + postMessage', async () => {
    const tmp = mkdtempSync(join(tmpdir(), 'plant-life-static-web-'));
    const out = join(tmp, 'dist');
    const prevExact = globalThis.exact;
    const prevDoc = globalThis.document;
    const prevAddEventListener = globalThis.addEventListener;
    globalThis.exact = {};

    try {
      // 1. Build apps/plant-life via `exact --static-web build` (release mode, zero warnings).
      const cmd = [...resolveExactCommand(ROOT), '--static-web', 'build', 'apps/plant-life', '--out', out, '--json'];
      const res = Bun.spawnSync(cmd, { cwd: ROOT, encoding: 'utf8' });
      expect(res.exitCode).toBe(0);
      const envelope = JSON.parse(res.stdout.toString());
      expect(envelope.verdict).toBe('pass');
      expect(envelope.findings ?? []).toEqual([]);
      const indexPath = join(out, 'index.html');
      expect(existsSync(indexPath)).toBe(true);
      const html = readFileSync(indexPath, 'utf8');
      expect(html).toContain('data-exact-world="world"');
      expect(html).toContain('worldExact.surfaceRecord=worldApplyRecord');

      // 2. Execute the emitted static-web activation script inside a minimal DOM seam
      //    and verify live exactSurface("world") decoding + postMessage(..., "world") delivery.
      const scripts = [...html.matchAll(/<script>([\s\S]*?)<\/script>/g)].map((m) => m[1]);
      expect(scripts.length).toBeGreaterThanOrEqual(1);
      const activation = scripts[scripts.length - 1];

      const makeEl = (tag) => {
        const el = {
          tagName: String(tag).toUpperCase(),
          localName: String(tag).toLowerCase(),
          dataset: {},
          attrs: new Map(),
          children: [],
          parentElement: null,
          _text: '',
          firstChild: null,
          isConnected: true,
          get textContent() {
            return this.children.length
              ? this.children.map((c) => c.textContent).join('')
              : this.firstChild
                ? this.firstChild.data
                : this._text;
          },
          set textContent(v) {
            this.children.length = 0;
            this._text = String(v);
            this.firstChild = { data: this._text };
          },
          get firstElementChild() {
            return this.children[0] ?? null;
          },
          get nextElementSibling() {
            if (!this.parentElement) return null;
            const i = this.parentElement.children.indexOf(this);
            return i >= 0 ? (this.parentElement.children[i + 1] ?? null) : null;
          },
          setAttribute(k, v) {
            const val = String(v);
            this.attrs.set(k, val);
            if (k.startsWith('data-')) {
              const camel = k.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase());
              this.dataset[camel] = val;
            }
          },
          getAttribute(k) {
            return this.attrs.has(k) ? this.attrs.get(k) : null;
          },
          removeAttribute(k) {
            this.attrs.delete(k);
          },
          insertBefore(child, ref) {
            if (child.parentElement) child.remove();
            child.parentElement = this;
            const i = ref ? this.children.indexOf(ref) : -1;
            if (i >= 0) this.children.splice(i, 0, child);
            else this.children.push(child);
            return child;
          },
          appendChild(child) {
            return this.insertBefore(child, null);
          },
          remove() {
            if (!this.parentElement) return;
            const i = this.parentElement.children.indexOf(this);
            if (i >= 0) this.parentElement.children.splice(i, 1);
            this.parentElement = null;
          },
          contains(other) {
            for (let cur = other; cur; cur = cur.parentElement) if (cur === this) return true;
            return false;
          },
          matches() {
            return false;
          },
          closest() {
            return null;
          },
          addEventListener() {},
          setSelectionRange() {},
          querySelector(sel) {
            const testId = /\[data-testid="([^"]+)"\]/.exec(sel)?.[1];
            const visit = (node) => {
              if (testId && node.getAttribute('data-testid') === testId) return node;
              for (const child of node.children) {
                const hit = visit(child);
                if (hit) return hit;
              }
              return null;
            };
            return visit(this);
          },
          querySelectorAll() {
            return [];
          },
        };
        return el;
      };

      const body = makeEl('body');
      const scriptEl = makeEl('script');
      body.appendChild(scriptEl);
      globalThis.document = {
        body,
        currentScript: scriptEl,
        activeElement: null,
        createElement: (tag) => makeEl(tag),
        createElementNS: (_ns, tag) => makeEl(tag),
        querySelector: (sel) => body.querySelector(sel),
        querySelectorAll: () => [],
        addEventListener() {},
      };
      globalThis.addEventListener = () => {};

      // Evaluate emitted activation script to register `exact.views`, `exact.surfaceRecord`, and pending world mount.
      new Function(activation)();

      expect(globalThis.exact.pendingSurfaces?.length).toBe(1);
      expect(globalThis.exact.pendingSurfaces[0].name).toBe('world');
      const mountedCanvas = globalThis.exact.views.get(globalThis.exact.pendingSurfaces[0].id);
      expect(mountedCanvas?.tagName).toBe('CANVAS');
      expect(mountedCanvas?.getAttribute('data-exact-world')).toBe('world');

      const coinsEl = () => body.querySelector('[data-testid="coins"]');
      const heldEl = () => body.querySelector('[data-testid="held"]');
      const lookBtn = () => body.querySelector('[data-testid="btn-look"]');
      expect(coinsEl()?.textContent).toBe('0c');

      const posted = [];
      let emitRecord = null;
      let resolveReady = null;
      let closeCount = 0;

      // Press Look button BEFORE bridge attaches -> queued in exact.pendingPosts.
      lookBtn().onclick({ stopPropagation() {} });
      expect(globalThis.exact.pendingPosts?.map((p) => p.text)).toEqual(['look next']);

      const bridge = attachWorldBridge({
        exact: globalThis.exact,
        mount(canvas, opts) {
          expect(canvas).toBe(mountedCanvas);
          emitRecord = opts.onRecord;
          const ready = new Promise((r) => {
            resolveReady = r;
          });
          return {
            ready,
            post(text) {
              posted.push(text);
              return true;
            },
            close() {
              closeCount += 1;
            },
          };
        },
      });

      // Press Overview button while mount is still opening -> queued behind 'look next'.
      body.querySelector('[data-testid="btn-overview"]').onclick({ stopPropagation() {} });
      expect(posted).toEqual([]);

      // Emit single-source Rust `hud_json` publication directly -> updates live DOM!
      emitRecord(
        {
          hud_json: JSON.stringify({
            coins: 20,
            heldName: 'Carrot',
            heldCount: 4,
            look: 1,
            lookName: 'Golden hour',
            timeLabel: '06:24',
            sky: 'Dawn',
            note: 'Bought Carrot seed (-10c)',
            shop: [{ kind: 3, name: 'Sunburst', rarity: 'Legendary', price: 120, owned: 1 }],
          }),
        },
        1,
      );

      expect(coinsEl()?.textContent).toBe('20c');
      expect(heldEl()?.textContent).toBe('Held: Carrot (4)');
      expect(body.querySelector('[data-testid="toast"]')?.textContent).toBe(
        'Bought Carrot seed (-10c)',
      );

      // Queued posts drain in exact FIFO order once ready.
      resolveReady(true);
      await bridge.ready;
      expect(posted).toEqual(['look next', 'overview']);

      // Live postMessage forwards raw plain text directly.
      body.querySelector('[data-testid="btn-closeup"]').onclick({ stopPropagation() {} });
      expect(posted).toEqual(['look next', 'overview', 'closeup']);

      // Close resets exactSurface("world") back to zero and closes handle once.
      bridge.close();
      bridge.close();
      expect(closeCount).toBe(1);
      expect(coinsEl()?.textContent).toBe('0c');
    } finally {
      globalThis.exact = prevExact;
      globalThis.document = prevDoc;
      globalThis.addEventListener = prevAddEventListener;
      rmSync(tmp, { recursive: true, force: true });
    }
  }, 60_000);

  test('extractHudJson passes Rust hud_json strings through and has no duplicated formatter', () => {
    expect(extractHudJson({ hud_json: '{"coins":42}' })).toBe('{"coins":42}');
    expect(extractHudJson('{"coins":7}')).toBe('{"coins":7}');
    expect(extractHudJson({ status: { coins: 10 } })).toBeNull();
    const src = readFileSync(join(ROOT, 'web/game/world-bridge.mjs'), 'utf8');
    expect(src).not.toContain('formatHudRecord');
    expect(src).not.toContain('LOOK_NAMES');
    expect(src).not.toContain('RARITIES');
  });

  test('W1 mount lifecycle: close before import() resolves yields 0 open/mount calls', async () => {
    let resolveImport = null;
    let mountCalls = 0;
    const lazy = createLazyMount(
      () =>
        new Promise((r) => {
          resolveImport = r;
        }),
    );
    const handle = lazy({}, {});
    handle.close();
    handle.close();
    resolveImport({
      mount() {
        mountCalls += 1;
        return { ready: Promise.resolve(true), post: () => true, close() {} };
      },
    });
    expect(await handle.ready).toBe(false);
    expect(mountCalls).toBe(0);
  });

  test('W1 mount lifecycle: close during async open() closes late handle exactly once and isolates replacement mount on same view ID', async () => {
    const exact = {
      records: [],
      surfaceRecord(name, value) {
        this.records.push([name, value]);
      },
    };
    const mounts = [];
    const bridge = attachWorldBridge({
      exact,
      options: { canvas: { id: 'c' } },
      mount: createHostMount((_canvas, opts) => {
        let resolveOpen = null;
        const entry = {
          opts,
          closed: 0,
          sent: [],
          resolve(value) {
            resolveOpen(value);
          },
        };
        mounts.push(entry);
        return new Promise((r) => {
          resolveOpen = r;
        });
      }),
    });

    // Mount A on view ID 7, queue a command, then destroy before A's open() resolves.
    exact.gpu.surface(7, 'world', []);
    exact.gpu.post('world', 'buy 0');
    expect(mounts.length).toBe(1);
    exact.gpu.destroy(7);

    // Mount B on the SAME view ID 7 with its own post.
    exact.gpu.surface(7, 'world', []);
    exact.gpu.post('world', 'hold 2');
    expect(mounts.length).toBe(2);

    // Late resolution of Mount A must close A's handle exactly once and NOT affect Mount B.
    mounts[0].resolve({
      send: (topic, text) => mounts[0].sent.push([topic, text]),
      close: () => {
        mounts[0].closed += 1;
      },
    });
    await Promise.resolve();
    await Promise.resolve();
    expect(mounts[0].closed).toBe(1);
    expect(mounts[0].sent).toEqual([]);

    // Stale publication from Mount A must be ignored.
    mounts[0].opts.onPublish('hud_json', '{"coins":999}');
    expect(exact.records.filter(([, v]) => v === '{"coins":999}')).toEqual([]);

    // Resolve Mount B: receives ONLY Mount B's post ('hold 2'), zero leakage of 'buy 0'!
    mounts[1].resolve({
      send: (topic, text) => mounts[1].sent.push([topic, text]),
      close: () => {
        mounts[1].closed += 1;
      },
    });
    expect(await bridge.ready).toBe(true);
    expect(mounts[1].sent).toEqual([['plant-life.say', 'hold 2']]);

    mounts[1].opts.onPublish('hud_json', '{"coins":55}');
    expect(exact.records[exact.records.length - 1]).toEqual(['world', '{"coins":55}']);

    // Double close closes Mount B exactly once.
    exact.gpu.destroy(7);
    exact.gpu.destroy(7);
    expect(mounts[1].closed).toBe(1);
    expect(mounts[0].closed).toBe(1);
  });

  test('W1 backpressure: failed post() is never popped or dropped from per-mount queue', async () => {
    const exact = { surfaceRecord() {} };
    let allow = false;
    let resolveReady = null;
    const delivered = [];
    const bridge = attachWorldBridge({
      exact,
      options: { canvas: {} },
      mount() {
        return {
          ready: new Promise((r) => {
            resolveReady = r;
          }),
          post(text) {
            if (!allow) return false;
            delivered.push(text);
            return true;
          },
          close() {},
        };
      },
    });

    exact.gpu.surface(1, 'world', []);
    exact.gpu.post('world', 'first');
    exact.gpu.post('world', 'second');

    resolveReady(true);
    await bridge.ready;
    expect(delivered).toEqual([]);
    expect(bridge.pendingCount).toBe(2);

    allow = true;
    bridge.flush();
    expect(delivered).toEqual(['first', 'second']);
    expect(bridge.pendingCount).toBe(0);
  });

  test('W1 release-by-default build plan, fail-closed dist checks, and atomic rebuild preservation', () => {
    const tmp = mkdtempSync(join(tmpdir(), 'plant-life-build-plan-'));
    try {
      const out = join(tmp, 'dist');
      const relCfg = parseBuildArgs(['--out', out], { root: ROOT });
      expect(relCfg.development).toBe(false);
      const relPlan = buildPlan(relCfg, {
        root: ROOT,
        stageDir: join(tmp, 'stage/app'),
        worldStageDir: join(tmp, 'stage/world-src'),
      });
      expect(relPlan.uiCommand).toContain('--static-web');
      expect(relPlan.uiCommand).not.toContain('--dev');
      expect(relPlan.wasmCommand).toContain('--game');
      expect(relPlan.wasmCommand).toContain('plant-life-contract-web');
      expect(relPlan.wasmCommand).not.toContain('--development');
      expect(relPlan.wasmEnv.GAME_WEB_DIST).toBe(join(tmp, 'stage/world-src'));

      // --development is explicit opt-in.
      const devCfg = parseBuildArgs(['--out', out, '--development'], { root: ROOT });
      const devPlan = buildPlan(devCfg, { root: ROOT, stageDir: join(tmp, 'stage/app') });
      expect(devPlan.uiCommand).toContain('--dev');
      expect(devPlan.wasmCommand).toContain('--development');

      // Bare --skip-wasm is refused (must pass --world-dir or --test-skip-wasm).
      expect(() => parseBuildArgs(['--out', out, '--skip-wasm'], { root: ROOT })).toThrow(
        /test-only/,
      );

      // Missing dist fails closed.
      expect(() => verifyWorldDist(join(tmp, 'missing'), { development: false })).toThrow(
        /missing world dist/,
      );

      // Development world dist fails closed in release mode.
      const devWorld = join(tmp, 'dev-world');
      writeFakeWorldDist(devWorld, { development: true });
      expect(() => verifyWorldDist(devWorld, { development: false })).toThrow(/non-release/);

      // Wrong bridge contract fails closed.
      const badBridge = join(tmp, 'bad-bridge-world');
      writeFakeWorldDist(badBridge, { development: false, corruptBridge: true });
      expect(() => verifyWorldDist(badBridge, { development: false })).toThrow(/plant-life\.say/);

      // Valid release world dist publishes atomically via buildWebApp.
      const goodWorld = join(tmp, 'good-world');
      writeFakeWorldDist(goodWorld, { development: false });
      const fakeUiRun = (cmd) => {
        const outIdx = cmd.indexOf('--out');
        const stageOut = cmd[outIdx + 1];
        mkdirSync(stageOut, { recursive: true });
        writeFileSync(
          join(stageOut, 'index.html'),
          '<!doctype html><body><canvas data-exact-world="world"></canvas><!-- release-v1 --></body></html>\n',
        );
        return { exitCode: 0 };
      };

      const cfg1 = parseBuildArgs(['--out', out, '--skip-wasm', '--world-dir', goodWorld], {
        root: ROOT,
      });
      buildWebApp(cfg1, { root: ROOT, run: fakeUiRun });
      expect(existsSync(join(out, 'world/embed.mjs'))).toBe(true);
      expect(readFileSync(join(out, 'index.html'), 'utf8')).toContain('release-v1');
      expect(readFileSync(join(out, 'index.html'), 'utf8')).toContain('./world-boot.mjs');
      const bootText = readFileSync(join(out, 'world-boot.mjs'), 'utf8');
      expect(bootText).toContain('./world/embed.mjs');
      expect(bootText).not.toContain('parseContractCommand');

      // A failed rebuild preserves the prior published release untouched!
      const failingCfg = parseBuildArgs(['--out', out, '--skip-wasm', '--world-dir', devWorld], {
        root: ROOT,
      });
      expect(() => buildWebApp(failingCfg, { root: ROOT, run: fakeUiRun })).toThrow(/non-release/);
      expect(readFileSync(join(out, 'index.html'), 'utf8')).toContain('release-v1');
      expect(existsSync(join(out, 'world/embed.mjs'))).toBe(true);
      expect(existsSync(join(out, 'world/protocol.mjs'))).toBe(false);
    } finally {
      rmSync(tmp, { recursive: true, force: true });
    }
  });
});

test('a canvas retired before activation stays retired and its queued commands expire', () => {
  // The pending canvases have no bundled game or pressed cursor.
  const runtime = readFileSync(join(ROOT, 'web/src/world.js'), 'utf8')
    .replaceAll(/\/\*(bundle|cursor)\{\*\/.*?\/\*\}else\{\*\/(.*?)\/\*\}\1\*\//gs, '$2');
  const session = exact => new Function('globalThis', runtime + '\nreturn {mount:worldMount,retire:worldUnmount,start:worldStart,post:worldPost};')({exact});
  const exact = {};
  const a = session(exact), b = session(exact);
  const retired = {}, active = {}, other = {};
  a.mount(retired, 'preview');
  a.post('old', 'preview');
  a.retire(retired);
  a.mount(active, 'preview');
  b.mount(other, 'game');
  a.post('new', 'preview');
  b.post('play', 'game');
  a.start();
  b.start();
  expect(exact.pendingSurfaces.map(row => exact.views.get(row.id))).toEqual([active, other]);
  expect(exact.pendingPosts.map(row => row.text)).toEqual(['new', 'play']);
  a.retire(active);
  expect(exact.pendingPosts.map(row => row.text)).toEqual(['play']);
  expect(exact.views.get(other._worldId)).toBe(other);
});
