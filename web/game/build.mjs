// bun web/game/build.mjs <app> [--out <dir>] [--development] [--toolchain stable|nightly]
//                             [--check] [--serve] [--port <n>]
import '../../game/web/bun-pin.mjs';
import {
  copyFileSync, cpSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync,
  readdirSync, realpathSync, renameSync, rmSync, writeFileSync,
} from 'node:fs';
import { homedir } from 'node:os';
import { basename, dirname, join, relative, resolve, sep } from 'node:path';
import { assertOutputDirectory, games, servedFile } from '../../game/web/build.mjs';
import { tool } from '../../tools/browser/paths.mjs';
import { mountAdapters } from './world-bridge.mjs';

const ROOT = resolve(import.meta.dir, '../..');
const BOOT = '<script type="module" src="./world-boot.mjs"></script>';
const REQUIRED = ['embed.mjs', 'host.mjs', 'worker.mjs', 'fixture.wasm', 'bridge.json', 'bytes.json'];
const DEVELOPMENT = ['looks', 'protocol.mjs', 'schema.mjs', 'plain.mjs', 'check'];
const DEV_HOOKS = [
  /\bdevelopment\s*:\s*\(\s*topic\s*,\s*bytes\s*\)/,
  /data\.type\s*===\s*['"]development['"]/,
];

function readJson(path) {
  try {
    return JSON.parse(readFileSync(path, 'utf8'));
  } catch (err) {
    throw new Error(`invalid ${basename(path)} in ${dirname(path)}: ${err.message}`);
  }
}

/** A Contract page is the embedded sibling of the world package declared by the app. */
export function contractWebApp(appDir, { pages = games, port = 8088 } = {}) {
  const dir = resolve(appDir);
  const manifest = join(dir, 'app.json');
  const { app, worlds } = readJson(manifest);
  const entries = Object.entries(worlds ?? {});
  const [[surface, world] = []] = entries;
  if (entries.length !== 1 || !surface.trim() || typeof world !== 'string' || !world.trim()) {
    throw new Error(`${manifest}: declare exactly one surface and its game package in worlds`);
  }
  const pkg = `${world}-contract-web`;
  const matches = Object.values(pages).filter(page => page.package === pkg);
  if (matches.length !== 1) {
    throw new Error(`${manifest}: expected one workspace page.mjs for ${pkg}, found ${matches.length}`);
  }
  const [page] = matches;
  const command = page.embed?.command;
  if (typeof command !== 'string' || !command.trim()) {
    throw new Error(`${pkg}: declare the HUD message topic in page.mjs embed.command`);
  }
  const target = { dir, surface, page, command, port, title: app?.name ?? basename(dir) };
  return {
    ...mountAdapters(command),
    parseBuildArgs: (argv, opts) => parseBuildArgs(target, argv, opts),
    buildPlan: (config, opts) => buildPlan(target, config, opts),
    verifyWorldDist: (dir, opts) => verifyWorldDist(target, dir, opts),
    verifyCombinedDist: (dir, opts) => verifyCombinedDist(target, dir, opts),
    renderWorldBoot: () => renderWorldBoot(target),
    buildWebApp: (config, opts) => buildWebApp(target, config, opts),
    main(argv = process.argv.slice(2)) {
      const config = parseBuildArgs(target, argv);
      buildWebApp(target, config);
      console.log(`${target.title} Web build (${config.development ? 'development' : 'release'}) ready at ${config.out}`);
      if (config.serve) serveDist(config.out, config.port);
    },
  };
}

function parseBuildArgs(target, argv, { root = ROOT } = {}) {
  const opt = (flag, fallback = null) => {
    const i = argv.indexOf(flag);
    if (i < 0) return fallback;
    if (!argv[i + 1] || argv[i + 1].startsWith('--')) throw new Error(`flag ${flag} requires a value`);
    return argv[i + 1];
  };
  const out = resolve(opt('--out', join(root, 'target', `${basename(target.dir)}-web-dist`)));
  const skipWasm = argv.includes('--skip-wasm');
  const testSkipWasm = argv.includes('--test-skip-wasm');
  const worldDir = opt('--world-dir');
  const toolchain = opt('--toolchain');
  const port = Number(opt('--port', target.port));
  const check = argv.includes('--check');
  if (skipWasm && !worldDir && !testSkipWasm) {
    throw new Error('--skip-wasm is test-only and requires --world-dir <dir> or --test-skip-wasm');
  }
  if (check && skipWasm) throw new Error('--check requires a fresh world build, remove --skip-wasm');
  if (toolchain && !['nightly', 'stable'].includes(toolchain)) {
    throw new Error(`unsupported --toolchain "${toolchain}", expected nightly or stable`);
  }
  if (!Number.isInteger(port) || port < 1 || port > 65535) throw new Error(`invalid --port "${port}"`);
  return {
    out, skipWasm, testSkipWasm, worldDir: worldDir && resolve(worldDir), toolchain, port, check,
    development: argv.includes('--development'), serve: argv.includes('--serve'),
  };
}

export function resolveExactCommand(root = ROOT) {
  const args = ['--locked', '-p', 'exact-cli', '--bin', 'exact'];
  if (process.env.EXACT_TEST_TOOLS !== undefined) return [tool(root, 'exact', args)];
  return ['cargo', 'run', '--quiet', ...args, '--'];
}

function buildPlan(target, config, {
  root = ROOT, stageDir, worldStageDir, bun = process.execPath, exactCommand = resolveExactCommand(root),
} = {}) {
  const app = target.dir.startsWith(root + sep) ? relative(root, target.dir) : target.dir;
  const uiCommand = [...exactCommand, '--static-web', 'build', app, '--out', stageDir];
  if (config.development) uiCommand.push('--dev');
  const wasm = [bun, 'game/web/build.mjs', '--game', target.page.name];
  if (config.development) wasm.push('--development');
  if (config.toolchain) wasm.push('--toolchain', config.toolchain);
  if (config.check) wasm.push('--check');
  const wasmEnv = worldStageDir ? { GAME_WEB_DIST: worldStageDir } : {};
  return { root, uiCommand, wasmCommand: config.skipWasm ? null : wasm, wasmEnv };
}

function verifyWorldDist({ page, command }, worldDir, { development = false } = {}) {
  if (!existsSync(worldDir)) throw new Error(`missing world dist directory: ${worldDir}`);
  const requireFile = file => {
    if (typeof file !== 'string' || relative(worldDir, resolve(worldDir, file)) !== file ||
        file.startsWith('..' + sep) || !lstatSync(join(worldDir, file), { throwIfNoEntry: false })?.isFile()) {
      throw new Error(`missing required world artifact "${file}" in ${worldDir}`);
    }
  };
  REQUIRED.forEach(requireFile);
  const bridge = readJson(join(worldDir, 'bridge.json'));
  if (bridge?.command !== command) {
    throw new Error(`world bridge.json must declare command "${command}", got ${JSON.stringify(bridge?.command)}`);
  }
  if (bridge.publications?.hud_json?.plain?.type !== 'string') {
    throw new Error('world bridge.json must declare a string "hud_json" publication');
  }
  if (!Array.isArray(bridge.files)) throw new Error('world bridge.json must list runtime files');
  bridge.files.forEach(requireFile);
  if (page.assets) {
    for (const file of ['assets/catalogue', 'assets/facts']) {
      if (!bridge.files.includes(file)) throw new Error(`${page.name} bridge.json must list ${file}`);
    }
  }
  const meta = readJson(join(worldDir, 'bytes.json'));
  if (meta?.game !== page.name) throw new Error(`world bytes.json must name ${page.name}`);
  if (!development) {
    if (meta.profile !== 'release') throw new Error(`refusing non-release world artifact (bytes.json profile=${meta.profile})`);
    if (!meta.optimizer) throw new Error('refusing unoptimized world artifact in release build');
    for (const file of DEVELOPMENT) {
      if (existsSync(join(worldDir, file))) throw new Error(`refusing development artifact "${file}" in release world dist`);
    }
    for (const file of new Set([...REQUIRED, ...bridge.files])) {
      if (!file.endsWith('.mjs')) continue;
      const text = readFileSync(join(worldDir, file), 'utf8');
      if (DEV_HOOKS.some(pattern => pattern.test(text))) {
        throw new Error(`refusing development hook in release world file ${file}`);
      }
    }
  }
  return { bridge, meta };
}

function renderWorldBoot({ surface, command }) {
  return `import { attachWorldBridge, mountAdapters } from './world-bridge.mjs';

export const { createHostMount, createLazyMount } = mountAdapters(${JSON.stringify(command)});

if (typeof globalThis.document === 'object') {
  attachWorldBridge({
    name: ${JSON.stringify(surface)},
    mount: createLazyMount(() => import('./world/embed.mjs')),
  });
}
`;
}

function verifyCombinedDist(target, stageDir, { development = false, expectWorld = true } = {}) {
  for (const file of ['index.html', 'world-bridge.mjs', 'world-boot.mjs']) {
    if (!existsSync(join(stageDir, file))) throw new Error(`combined build missing "${file}" in ${stageDir}`);
  }
  if (!development && existsSync(join(stageDir, 'provenance.json'))) {
    throw new Error('refusing development UI artifact "provenance.json" in a release build');
  }
  const html = readFileSync(join(stageDir, 'index.html'), 'utf8');
  const boot = html.indexOf(BOOT);
  if (boot < 0 || boot !== html.lastIndexOf(BOOT) || boot > html.search(/<\/body>/i)) {
    throw new Error('index.html must load ./world-boot.mjs once inside <body>');
  }
  if (!html.includes(`data-exact-world="${target.surface}"`)) {
    throw new Error(`index.html must render the embedded world canvas surface "${target.surface}"`);
  }
  if (readFileSync(join(stageDir, 'world-boot.mjs'), 'utf8') !== renderWorldBoot(target)) {
    throw new Error('world-boot.mjs must mount the declared surface through ./world/embed.mjs');
  }
  if (expectWorld) return verifyWorldDist(target, join(stageDir, 'world'), { development });
}

/** Atomically swaps `stageDir` into `outDir` (both in the same parent dir),
 *  restoring the prior `outDir` on rename failure. */
export function atomicPublish(stageDir, outDir) {
  const parent = dirname(outDir);
  mkdirSync(parent, { recursive: true });
  const hasExisting = existsSync(outDir);
  const backupDir = join(
    parent,
    `.${basename(outDir)}.prev-${process.pid}-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
  );

  if (hasExisting) {
    renameSync(outDir, backupDir);
  }
  try {
    renameSync(stageDir, outDir);
  } catch (err) {
    if (hasExisting && existsSync(backupDir) && !existsSync(outDir)) {
      renameSync(backupDir, outDir);
    }
    throw err;
  }
  if (hasExisting) {
    rmSync(backupDir, { recursive: true, force: true });
  }
}

function buildWebApp(target, config, { root = ROOT, run = Bun.spawnSync } = {}) {
  const parent = dirname(config.out);
  mkdirSync(parent, { recursive: true });
  if (existsSync(config.out)) {
    const out = realpathSync(config.out);
    assertOutputDirectory(out, realpathSync(root), homedir(), existsSync(join(out, '.git')));
    const app = realpathSync(target.dir);
    if (!lstatSync(config.out).isDirectory() || app === out || app.startsWith(out + sep) ||
        (readdirSync(out).length && !existsSync(join(out, 'world-boot.mjs')))) {
      throw new Error('choose an empty --out directory or a previous game publication');
    }
  }
  const stageRoot = mkdtempSync(join(parent, `.${basename(target.dir)}-web-stage-`));
  const stageDir = join(stageRoot, 'app');
  const worldStageDir = join(stageRoot, 'world-src');
  const world = join(stageDir, 'world');
  try {
    const plan = buildPlan(target, config, { root, stageDir, worldStageDir });
    const invoke = (kind, cmd, options = {}) => {
      const result = run(cmd, { cwd: root, stdio: ['inherit', 'inherit', 'inherit'], ...options });
      if (result?.exitCode !== 0) throw new Error(`${kind} build failed with exit code ${result?.exitCode ?? 1}`);
    };
    invoke('UI', plan.uiCommand);
    if (plan.wasmCommand) {
      mkdirSync(worldStageDir);
      invoke('WASM', plan.wasmCommand, { env: { ...process.env, ...plan.wasmEnv } });
      if (!config.development && config.check && target.page.check?.example) {
        renameSync(join(worldStageDir, 'check'), join(stageRoot, 'check'));
      }
      renameSync(worldStageDir, world);
    } else if (config.worldDir) {
      cpSync(config.worldDir, world, { recursive: true });
    } else if (!config.testSkipWasm) {
      throw new Error('missing world dist, supply --world-dir for --skip-wasm');
    }
    copyFileSync(join(import.meta.dir, 'world-bridge.mjs'), join(stageDir, 'world-bridge.mjs'));
    writeFileSync(join(stageDir, 'world-boot.mjs'), renderWorldBoot(target));
    const index = join(stageDir, 'index.html');
    const html = readFileSync(index, 'utf8');
    if (!html.includes(BOOT)) writeFileSync(index, html.replace(/<\/body>/i, BOOT + '</body>'));

    const verified = verifyCombinedDist(target, stageDir, {
      development: config.development, expectWorld: !!(plan.wasmCommand || config.worldDir),
    });
    if (verified) {
      // A published copy must never claim the page builder's private scratch directory.
      verified.meta.directory = null;
      writeFileSync(join(world, 'bytes.json'), JSON.stringify(verified.meta, null, 2) + '\n');
    }
    atomicPublish(stageDir, config.out);
    return { out: config.out, plan, development: config.development };
  } finally {
    rmSync(stageRoot, { recursive: true, force: true });
  }
}

function serveDist(out, port) {
  Bun.serve({
    port,
    hostname: '127.0.0.1',
    fetch(req) {
      const file = servedFile(out, decodeURIComponent(new URL(req.url).pathname));
      if (!file || !existsSync(file)) return new Response('Not found', { status: 404 });
      const body = Bun.file(file);
      return new Response(body, {
        headers: {
          'content-type': file.endsWith('.mjs') ? 'application/javascript; charset=utf-8' : body.type,
          'cross-origin-opener-policy': 'same-origin',
          'cross-origin-embedder-policy': 'require-corp',
        },
      });
    },
  });
  console.log(`Serving at http://127.0.0.1:${port}/`);
}

if (import.meta.main) {
  const [app, ...argv] = process.argv.slice(2);
  if (!app || app.startsWith('-')) throw new Error('usage: bun web/game/build.mjs <app> [--out <dir>]');
  contractWebApp(app).main(argv);
}
