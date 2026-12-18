// Produces a file:// page that contains its code, game schema and Wasm.
import '../../bun-pin.mjs';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';

const dir = import.meta.dir;
const manifest = join(dir, '../../Cargo.toml');
function cargo(...args) {
  const result = Bun.spawnSync(['cargo', ...args], {cwd: dir, stdout: 'pipe', stderr: 'inherit'});
  if (result.exitCode !== 0) throw Error('Cargo exited with ' + result.exitCode);
  return result.stdout.toString();
}
const build = cargo('build', '--manifest-path', manifest, '--release', '--target', 'wasm32-unknown-unknown',
  '--example', 'canvas2d_wasm', '--message-format=json', '-j4');
const artifact = build.trim().split('\n').map(line => JSON.parse(line))
  .find(row => row.reason === 'compiler-artifact' && row.target.name === 'canvas2d_wasm');
const wasm = await readFile(artifact.filenames.find(file => file.endsWith('.wasm')));
const source = cargo('run', '--quiet', '--manifest-path', manifest, '--example', 'canvas2d_schema', '-j4');
const {actions, input, bridgeWire, publications, seed, tickRate} =
  await import('data:text/javascript;base64,' + Buffer.from(source).toString('base64'));
const bundle = await Bun.build({
  entrypoints: [join(dir, 'page.mjs')], target: 'browser', format: 'esm',
  define: {
    BRIDGE: 'true',
    CANVAS_SCHEMA: JSON.stringify({actions, input, bridgeWire, publications, seed: String(seed), tickRate}),
    CANVAS_WASM: JSON.stringify(wasm.toString('base64')),
  },
});
if (!bundle.success) throw new AggregateError(bundle.logs, 'Could not build the offline page');
const javascript = await bundle.outputs[0].text();
const html = await readFile(join(dir, 'page.html'), 'utf8');
const out = resolve(process.argv[2] ?? 'game/target/canvas2d/index.html');
await mkdir(dirname(out), {recursive: true});
await writeFile(out, html.replace('/* offline game */', () => javascript.replace(/<\/script/gi, '<\\/script')));
console.log(out);
