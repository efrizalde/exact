// The page build bundles with the version of rolldown the root package.json pins and with no
// other: the guard refuses at evaluation, the package refuses a native binding of another
// version, and the guard is the only module outside tests that names the bundler.
// `bun test game/web/tests/bundler-pin.test.mjs`.
import assert from 'node:assert/strict';
import { afterAll, test } from 'bun:test';
import { cpSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { parseAst } from 'rolldown/parseAst';
import { assertBundlerVersion } from '../bundler-pin.mjs';

const ROOT = resolve(import.meta.dir, '../../..');
const PIN = JSON.parse(readFileSync(join(ROOT, 'package.json'), 'utf8')).devDependencies.rolldown;
const GUARD = 'game/web/bundler-pin.mjs', BUILD = 'game/web/build.mjs', GARDEN = 'game/fixtures/plant-life/build.mjs';
const scratch = mkdtempSync(join(tmpdir(), 'bundler-pin-'));
afterAll(() => rmSync(scratch, { recursive: true, force: true }));
const escaped = text => text.replaceAll('.', '\\.');

test('only the pinned version passes, and a refusal names both versions and the fix', () => {
  assertBundlerVersion(PIN, PIN);
  for (const other of ['1.3.4', '1.2.8', `${PIN}-beta.1`, '']) {
    assert.throws(() => assertBundlerVersion(other, PIN), new RegExp(`rolldown ${escaped(other)} is not the pinned rolldown ${escaped(PIN)}; fix: run bun install --frozen-lockfile`));
  }
  for (const loose of [`^${PIN}`, `~${PIN}`, 'latest', '1.2', null]) {
    assert.throws(() => assertBundlerVersion(PIN, loose), /is not one version; fix: write <major>\.<minor>\.<patch> in package\.json/);
  }
});

// A tree whose package.json pins `pinned`, with this checkout's guard and installed packages;
// `binding` gives the bundler's native binding package another version than the bundler's own.
function evaluate(pinned, binding) {
  const tree = mkdtempSync(join(scratch, 'tree-')), from = join(ROOT, 'node_modules'), to = join(tree, 'node_modules');
  mkdirSync(join(tree, 'game/web'), { recursive: true });
  writeFileSync(join(tree, 'package.json'), JSON.stringify({ devDependencies: { rolldown: pinned } }));
  cpSync(join(ROOT, GUARD), join(tree, GUARD));
  if (!binding) symlinkSync(from, to);
  else {
    mkdirSync(join(to, '@rolldown'), { recursive: true });
    cpSync(join(from, 'rolldown'), join(to, 'rolldown'), { recursive: true });
    for (const name of readdirSync(from)) if (!['rolldown', '@rolldown', '.bin'].includes(name)) symlinkSync(join(from, name), join(to, name));
    let bindings = 0;
    for (const name of readdirSync(join(from, '@rolldown'))) {
      const source = join(from, '@rolldown', name), copy = join(to, '@rolldown', name);
      if (!name.startsWith('binding-')) { symlinkSync(source, copy); continue; }
      mkdirSync(copy); bindings++;
      for (const file of readdirSync(source)) {
        if (file === 'package.json') writeFileSync(join(copy, file), JSON.stringify({ ...JSON.parse(readFileSync(join(source, file), 'utf8')), version: binding }));
        else symlinkSync(join(source, file), join(copy, file));
      }
    }
    assert(bindings > 0, 'the installed bundler has a native binding package to stand in for');
  }
  const env = { ...process.env }; delete env.NAPI_RS_ENFORCE_VERSION_CHECK;
  const child = Bun.spawnSync([process.execPath, '-e', `const { rolldown } = await import('./${GUARD}'); console.log(typeof rolldown);`], { cwd: tree, env, stdout: 'pipe', stderr: 'pipe', timeout: 60000 });
  return { status: child.exitCode, out: child.stdout.toString().trim(), err: child.stderr.toString() };
}

test('importing the guard refuses a bundler the tree does not pin, before it hands one over', () => {
  const pinned = evaluate(PIN);
  assert.deepEqual([pinned.status, pinned.out], [0, 'function'], pinned.err);
  const other = evaluate('0.0.1');
  assert.notEqual(other.status, 0, 'a bundler other than the pinned one was handed over');
  assert.equal(other.out, '');
  assert.match(other.err, new RegExp(`rolldown ${escaped(PIN)} is not the pinned rolldown 0\\.0\\.1`));
});

test('the pinned bundler with a native binding of another version is refused', () => {
  const same = evaluate(PIN, PIN);
  assert.deepEqual([same.status, same.out], [0, 'function'], same.err);
  const mixed = evaluate(PIN, '0.0.1');
  assert.notEqual(mixed.status, 0, 'a native binding of another version was handed over');
  assert.equal(mixed.out, '');
  assert.match(mixed.err, new RegExp(`expected ${escaped(PIN)} but got 0\\.0\\.1`));
});

// What a module's source names: the specifier of every import and re-export at its top level,
// and every string it writes whole (a quoted string, or a template with nothing substituted),
// which is how `import()`, `require` and `import.meta.resolve` would name a package.
function names(text) {
  const program = parseAst(text), strings = [], top = [];
  for (const node of program.body) {
    if (typeof node.source?.value === 'string') top.push(node.source.value);
    for (const init of node.type === 'VariableDeclaration' ? node.declarations.map(d => d.init) : node.type === 'ExpressionStatement' ? [node.expression] : []) {
      if (init?.type === 'AwaitExpression' && init.argument.type === 'ImportExpression' && typeof init.argument.source.value === 'string') top.push(init.argument.source.value);
    }
  }
  const walk = node => {
    if (!node || typeof node !== 'object') return;
    if (Array.isArray(node)) return node.forEach(walk);
    if (node.type === 'Literal' && typeof node.value === 'string') strings.push(node.value);
    if (node.type === 'TemplateLiteral' && node.quasis.length === 1) strings.push(node.quasis[0].value.cooked);
    for (const key in node) if (key !== 'type') walk(node[key]);
  };
  walk(program);
  return { strings, top, program };
}
function census(read = file => readFileSync(join(ROOT, file), 'utf8')) {
  const listed = Bun.spawnSync(['git', '-c', 'core.excludesFile=', 'ls-files', '--cached', '--others', '--exclude-standard', '-z', '--', 'game', 'gpu'], { cwd: ROOT, stdout: 'pipe', stderr: 'pipe' });
  assert.equal(listed.exitCode, 0, listed.stderr.toString());
  const modules = listed.stdout.toString().split('\0').filter(file => file.endsWith('.mjs') && !/(^|\/)tests\/|\.test\.mjs$/.test(file));
  for (const file of [GUARD, BUILD, GARDEN]) assert(modules.includes(file), `the census reads ${file}`);
  const direct = modules.filter(file => file !== GUARD && names(read(file)).strings.includes('rolldown'));
  assert.deepEqual(direct, [], `${direct.join(', ')} names the bundler itself; fix: import rolldown from ${GUARD}`);
  assert(names(read(BUILD)).top.includes('./bundler-pin.mjs'), `${BUILD} does not take its bundler from ${GUARD} at its top level`);
  // The garden's build rewrites its art and then starts the page build: it asks the guard first.
  const garden = names(read(GARDEN)).program.body, at = test => garden.findIndex(node => test(JSON.stringify(node)));
  const asks = at(node => node.includes('"../../web/bundler-pin.mjs"')), writes = at(node => /"callee":\{[^{}]*"name":"make"/.test(node));
  assert(writes >= 0 && asks >= 0 && asks < writes, `${GARDEN} rewrites its art before it asks ${GUARD}`);
}

test('the page build takes its bundler from the guard, and nothing else under game/ or gpu/ names it', () => {
  census();
  const seeded = (file, change) => () => census(path => { const text = readFileSync(join(ROOT, path), 'utf8'); if (path !== file) return text; const changed = change(text); assert.notEqual(changed, text, `the seed changes ${file}`); return changed; });
  const guarded = "const { rolldown } = await import('./bundler-pin.mjs');";
  assert.throws(seeded(BUILD, text => text.replace("import('./bundler-pin.mjs')", "import('rolldown')")), /game\/web\/build\.mjs names the bundler itself/);
  assert.throws(seeded(BUILD, text => text.replace(guarded, `async function unused() { ${guarded} }\nconst { rolldown } = await import(\`rolldown\`);`)), /game\/web\/build\.mjs names the bundler itself/);
  assert.throws(seeded(BUILD, text => text.replace(guarded, `async function unused() { ${guarded} }\nconst rolldown = null;`)), /does not take its bundler from .* at its top level/);
  assert.throws(seeded('game/web/pages.mjs', text => `import { rolldown } from 'rolldown';\n${text}`), /game\/web\/pages\.mjs names the bundler itself/);
  assert.throws(seeded('game/web/pages.mjs', text => `${text}\nconst bundler = require('rolldown');`), /game\/web\/pages\.mjs names the bundler itself/);
  assert.throws(seeded('game/dev/serve.mjs', text => `${text}\nconst bundler = await import(import.meta.resolve('rolldown'));`), /game\/dev\/serve\.mjs names the bundler itself/);
  assert.throws(seeded(GARDEN, text => text.replace(/(await import\('\.\.\/\.\.\/web\/bundler-pin\.mjs'\);[^\n]*\n)(make\([^\n]*\n)/, '$2$1')), /rewrites its art before it asks/);
});
