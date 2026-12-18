import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { brotliCompressSync, constants } from 'node:zlib';
import { parseAst } from 'rolldown/parseAst';
import { cdpBrowser, suiteBrowser } from '../../../tools/browser/launch.mjs';
import { tool } from '../../../tools/browser/paths.mjs';
import { fixtureDeadlineMs } from '../../../web/tests/support/browser.mjs';

const root = resolve(import.meta.dir, '../../..');
const ids = size => Array.from({ length: size }, (_, i) => `activation-${i}`);
const rowIds = ids(8);
const sizes = [8, 64];
const awaited = JSON.parse(readFileSync(new URL('./awaited.json', import.meta.url), 'utf8'));
const sourceBudget = new URL('./source-budget.json', import.meta.url);
const strict = process.env.EXACT_WEB_STARTUP_STRICT === '1';
const bodyLaws = ['function-body-count', 'executable-body-bytes'];
const taskLaw = 'cold-task-over-50ms';
const browserCaseDeadlineMs = fixtureDeadlineMs * 3;
const pages = new Map();
const standalone = process.env.EXACT_TEST_TOOLS === undefined;
const explicitPublisher = standalone ? process.env.EXACT_WEB_STARTUP_PUBLISHER : undefined;
const controlPublisher = standalone ? process.env.EXACT_WEB_STARTUP_MAIN : undefined;
let browser, temp, testPublisher;

function site(html) {
  const body = brotliCompressSync(html, { params: {
    [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_LGWIN]: 22,
  } });
  return Bun.serve({
    hostname: '127.0.0.1', port: 0,
    fetch(request) {
      if (new URL(request.url).pathname !== '/') return new Response(null, { status: 404 });
      return new Response(body, { headers: { 'content-type': 'text/html; charset=utf-8', 'content-encoding': 'br' } });
    },
  });
}

function publish(app, mode, output, publisher = explicitPublisher ||
    (testPublisher ??= tool(root, 'exact', ['-p', 'exact-cli', '--bin', 'exact']))) {
  const args = ['--static-web', 'build', app, '--out', output];
  if (mode === 'development') args.push('--dev');
  const result = Bun.spawnSync([publisher,...args], {cwd:root});
  expect(result.exitCode, result.stdout.toString()+result.stderr.toString()).toBe(0);
  return readFileSync(join(output,'index.html'),'utf8');
}

beforeAll(async () => {
  temp = mkdtempSync(join(tmpdir(), 'exact-turn-startup-'));
  for (const [size, mode] of sizes.flatMap(size => ['release','development'].map(mode => [size,mode]))) {
    const output = join(temp, `${size}-${mode}`);
    pages.set(`/${size}/${mode}/`, publish(join(import.meta.dir,String(size)),mode,output));
  }
}, 90000);

afterAll(async () => {
  try { await browser?.close(); }
  finally { if (temp) rmSync(temp, { recursive: true, force: true }); }
});

function classicScripts(html) {
  return [...html.matchAll(/<script>([\s\S]*?)<\/script>/gi)].map(match => [match.index, match[0], match[1]]);
}

function activation(html) {
  const scripts = classicScripts(html).filter(([, , source]) =>
    [...syntax(parseAst(source))].some(({ type, id, init }) =>
      type === 'VariableDeclarator' && id.name === 'r' && init?.property?.name === 'parentElement' &&
      init.object?.object?.name === 'document' && init.object.property?.name === 'currentScript'));
  expect(scripts, 'one mount activation script').toHaveLength(1);
  return scripts[0];
}

function executableScript(html) {
  return activation(html)[2];
}

function editActivation(html, edit) {
  const [at, tag, source] = activation(html);
  return html.slice(0, at) + '<script>' + edit(source) + '</script>' + html.slice(at + tag.length);
}

function* syntax(node) {
  if (!node || typeof node !== 'object') return;
  if (typeof node.type === 'string') yield node;
  for (const child of Object.values(node)) {
    if (Array.isArray(child)) {
      for (const entry of child) yield* syntax(entry);
    } else if (child && typeof child === 'object') yield* syntax(child);
  }
}

function measureBodies(source) {
  const tree = parseAst(source);
  const bodies = [...syntax(tree)]
    .filter(node => ['FunctionDeclaration', 'FunctionExpression', 'ArrowFunctionExpression'].includes(node.type))
    .map(({ body }) => body)
    .sort((a, b) => a.start - b.start || b.end - a.end);
  if (bodies.length === 0) throw Error('The release script contains no parsed function bodies');
  // Count the union of the original byte ranges. A nested body is already
  // part of its enclosing executable text, including in an initializer.
  let end = 0, bytes = 0;
  for (const body of bodies) {
    if (body.end <= end) continue;
    bytes += Buffer.byteLength(source.slice(Math.max(end, body.start), body.end));
    end = body.end;
  }
  return { functions: bodies.length, bytes };
}

function bodyFailures(small, large) {
  return [
    ...(small.functions === large.functions ? [] : [bodyLaws[0]]),
    ...(small.bytes === large.bytes ? [] : [bodyLaws[1]]),
  ];
}

function checkAwaited(laws, failures, readings) {
  for (const law of awaited.laws) expect([...bodyLaws, taskLaw]).toContain(law);
  expect(failures, JSON.stringify(readings)).toEqual(strict ? [] : laws.filter(law => awaited.laws.includes(law)));
}

test('release function-body count and executable-body bytes are equal at 8 and 64 rows', () => {
  const readings = sizes.map(size => {
    const source = executableScript(pages.get(`/${size}/release/`));
    return { rows: size, ...measureBodies(source), scriptBytes: Buffer.byteLength(source) };
  });
  console.info('TURN_STARTUP_SOURCE=' + JSON.stringify(readings));
  checkAwaited(bodyLaws, bodyFailures(...readings), readings);
  const budget = JSON.parse(readFileSync(sourceBudget, 'utf8'));
  if (process.env.EXACT_WEB_STARTUP_RECORD_SOURCE === '1') {
    budget.functions = Math.max(...readings.map(reading => reading.functions));
    budget.bytes = Math.max(...readings.map(reading => reading.bytes));
    writeFileSync(sourceBudget, JSON.stringify(budget, null, 2) + '\n');
  }
  for (const reading of readings) {
    expect(reading.functions).toBeLessThanOrEqual(budget.functions);
    expect(reading.bytes).toBeLessThanOrEqual(budget.bytes);
  }
});

test('the release source-byte ceiling refuses one extra byte', () => {
  const { bytes: bodyByteCeiling } = JSON.parse(readFileSync(sourceBudget, 'utf8'));
  const source = executableScript(pages.get('/64/release/'));
  const bytes = measureBodies(source).bytes;
  expect(bytes, 'release source must fit before seeding an extra byte').toBeLessThanOrEqual(bodyByteCeiling);
  const outer = exposure(source).bodies.find(body => body.depth === 0 && body.span > source.length / 2);
  expect(source[outer.start]).toBe('{');
  const padding = ' '.repeat(bodyByteCeiling - bytes + 1);
  const oversized = source.slice(0, outer.start + 1) + padding + source.slice(outer.start + 1);
  const seeded = measureBodies(oversized).bytes;
  expect(seeded).toBe(bodyByteCeiling + 1);
  expect(() => expect(seeded).toBeLessThanOrEqual(bodyByteCeiling)).toThrow();
  console.info('TURN_STARTUP_BYTE_SEED=' + JSON.stringify({ bytes, ceiling: bodyByteCeiling, seeded }));
});

// The outer activation function accounts for up to one copy of the script.
// Its sibling bodies account for another, with a quarter left for small local callbacks.
const exposureLimit = 2.25;

function exposure(source) {
  const stack = [], bodies = [];
  const bytes = (start, end) => Buffer.byteLength(source.slice(start, end));
  function walk(node) {
    if (!node || typeof node !== 'object') return;
    const functionNode = ['FunctionDeclaration', 'FunctionExpression', 'ArrowFunctionExpression'].includes(node.type);
    for (const [key, child] of Object.entries(node)) {
      if (functionNode && key === 'body') continue;
      if (Array.isArray(child)) child.forEach(walk);
      else walk(child);
    }
    if (functionNode) {
      const { start, end } = node.body;
      const span = bytes(start, end);
      const parent = stack.at(-1);
      if (parent) parent.own -= span;
      const body = { start, end, span, own: span, depth: stack.length, name: node.id?.name };
      stack.push(body);
      bodies.push(body);
      walk(node.body);
      stack.pop();
    }
  }
  walk(parseAst(source));
  const scriptBytes = Buffer.byteLength(source);
  const fullSpan = bodies.reduce((sum, body) => sum + body.span, 0);
  return { scriptBytes, fullSpan, ratio: fullSpan / scriptBytes, bodies };
}

function exposureReading(fixture, source) {
  const started = performance.now();
  const { bodies, ...reading } = exposure(source);
  expect(bodies.length).toBeGreaterThan(0);
  expect(bodies.every(body => body.own >= 0)).toBe(true);
  const deepest = Math.max(...bodies.map(body => body.depth));
  const largest = (depth, count) => bodies.filter(body => body.depth >= depth)
    .sort((a, b) => b.span - a.span).slice(0, count)
    .map(({ start, span, own, depth, name }) => ({ span, own, depth, name, source: source.slice(start, start + 42) }));
  return { fixture, ...reading, bodies: bodies.length, deepest, largest: largest(1, 8),
    nested: largest(2, 3), ms: performance.now() - started };
}

function exposureFailures(readings) {
  return readings.filter(reading => reading.ratio > exposureLimit).map(reading => reading.fixture);
}

test('release activation bounds total lexical span on both row counts and routed pages', () => {
  const readings = sizes.map(size => exposureReading(size, executableScript(pages.get(`/${size}/release/`))));
  readings.push(exposureReading('paint-navigate', executableScript(guardedPage('release'))));
  for (const fixture of ['turn', 'tabs', 'routes', 'turn-startup/slots']) {
    const out = join(temp, `exposure-${fixture.replaceAll('/', '-')}`);
    const html = publish(join(import.meta.dir, '..', fixture), 'release', out);
    const scripts = classicScripts(html);
    expect(scripts).toHaveLength(1);
    readings.push(exposureReading(fixture, scripts[0][2]));
    if (fixture === 'tabs' || fixture === 'routes') {
      const modules = readdirSync(join(out, 'regions')).filter(file => file.endsWith('.js'));
      expect(modules.length).toBeGreaterThan(0);
      for (const file of modules)
        readings.push(exposureReading(`${fixture}/${file}`, readFileSync(join(out, 'regions', file), 'utf8')));
    }
  }
  console.info('TURN_STARTUP_EXPOSURE=' + JSON.stringify(readings));
  expect(readings[0].fullSpan).toBe(readings[1].fullSpan);
  expect(exposureFailures(readings)).toEqual([]);
}, 45000);

test('nesting guarded routed activation under additional first calls exceeds the lexical span bound', () => {
  const html = guardedPage('release');
  const scripts = classicScripts(html);
  expect(scripts).toHaveLength(2);
  const source = executableScript(html);
  expect(source).toBe(scripts[1][2]);
  const outer = exposure(source).bodies.filter(body => body.depth === 0 && body.span > source.length / 2);
  expect(outer).toHaveLength(1);
  const [{ start, end }] = outer;
  expect(source[start] + source[end - 1]).toBe('{}');
  const nested = editActivation(html, script => script.slice(0, start + 1) + '(()=>{(()=>{' +
    script.slice(start + 1, end - 1) + '})();})();' + script.slice(end - 1));
  expect(classicScripts(nested)[0][2]).toBe(scripts[0][2]);
  const control = exposureReading('control', source);
  const seed = exposureReading('nested activation', executableScript(nested));
  expect(seed.bodies).toBe(control.bodies + 2);
  expect(seed.fullSpan).toBeGreaterThan(control.fullSpan + source.length);
  expect(exposureFailures([seed])).toEqual(['nested activation']);
  console.info('TURN_STARTUP_EXPOSURE_SEED=' + JSON.stringify({ ratio: seed.ratio, fullSpan: seed.fullSpan }));
});

function guardedPage(mode) {
  const fixture = join(root, 'web/tests/fixtures/viewport');
  const source = 'routes nav:\n  home "/" render=build\n  away "/away" render=build\n' +
    readFileSync(join(fixture, 'paint-navigate.contract'), 'utf8');
  return variant('guarded', source, mode, fixture);
}

function markerPage(mode, suffix, fixture = join(import.meta.dir, '8')) {
  const base = readFileSync(join(fixture, 'app.contract'), 'utf8');
  const main = '    main navigationKey=`${top(nav).id}`';
  return variant('authored-marker', hook(base, main, main + suffix), mode, fixture);
}

for (const mode of ['release', 'development']) {
  test(`${mode} omits inert Back factories`, () => {
    const unused = ' const $num= published=nav; inert Back';
    const html = markerPage(mode, ` navigationBack=(count < 0 ? "${unused}" : "")`);
    expect(executableScript(html).includes(unused)).toBe(false);
  });

  test(`${mode} preserves authored runtime spellings through publication and a turn`, async () => {
    const marker = 'const $num= published=nav; $slice(';
    const html = markerPage(mode, `\n      text (count >= 0 ? "${marker}" : "") testId="marker"`, join(import.meta.dir, '../turn'));
    const declarations = [...syntax(parseAst(executableScript(html)))].filter(node =>
      node.type === 'VariableDeclarator').map(node => node.id.name);
    expect(declarations.filter(name => name === '$num')).toHaveLength(1);
    expect(declarations).not.toContain('$slice');
    await inPage('markers', mode, {}, async (page, url) => {
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      expect((await page.goto(url)).ok()).toBe(true);
      expect(await page.getByTestId('marker').textContent()).toBe(marker);
      await page.getByTestId('load-64').click();
      const port = page.getByTestId('rows');
      const rows = port.getByRole('listitem');
      const first = rows.first();
      await first.waitFor({ state: 'visible' });
      expect(await first.getByText('0.50', { exact: true }).count()).toBe(2);
      expect(await first.getByText('64', { exact: true }).count()).toBe(1);
      expect(await first.getAttribute('aria-setsize')).toBe('64');
      expect(await rows.count()).toBeLessThan(64);
      expect(await first.evaluate(row => {
        const port = row.closest('[role=list]');
        const top = port.getBoundingClientRect().top;
        return row.getBoundingClientRect().top === top && port.scrollHeight > port.clientHeight;
      })).toBe(true);
      expect(await page.getByTestId('marker').textContent()).toBe(marker);
      expect(errors).toEqual([]);
    }, html);
  }, 30000);
}

function siteRecords(html) {
  const tables = [...html.matchAll(/<script type="application\/json">([\s\S]*?)<\/script>/g)];
  expect(tables).toHaveLength(1);
  const [group] = JSON.parse(tables[0][1]);
  return group;
}

test('both publications keep distinct sites in inert records and share the node functions', () => {
  for (const mode of ['release','development']) {
    const counts = sizes.map(size => {
      const html = pages.get(`/${size}/${mode}/`), group = siteRecords(html);
      expect(group.map(row => row[4])).toEqual(ids(size));
      expect(new Set(group.flatMap(row => row.slice(0,3))).size).toBe(3*size);
      expect(new Set(group.map(row => row[3])).size).toBe(size);
      const nodes = [...syntax(parseAst(executableScript(html)))];
      return nodes.filter(n => n.type === 'FunctionDeclaration' && n.id?.name.startsWith('shape') && n.body.body.some(stmt =>
        stmt.type === 'ReturnStatement' && stmt.argument?.type === 'ObjectExpression' &&
        stmt.argument.properties.some(prop => prop.key?.name === 'tag'))).length;
    });
    expect(counts).toEqual([3,3]);
  }
});

test('emitting another copy of the increment action fails both source bounds', () => {
  const source = executableScript(pages.get('/64/release/'));
  // The original turn button stays on the existing lowering when the added
  // row shapes start sharing code. Duplicate its action at that call site.
  const nodes = [...syntax(parseAst(source))];
  const buttons = nodes.filter(node =>
    node.type === 'ObjectExpression' && node.properties.some(property =>
      property.key?.value === 'data-testid' && property.value?.value === 'increment'));
  expect(buttons).toHaveLength(1);
  const objects = nodes.filter(node =>
    node.type === 'ObjectExpression' && node.properties.some(property => property.value?.start === buttons[0].start));
  expect(objects).toHaveLength(1);
  const press = objects[0].properties.find(property => property.key?.name === 'press')?.value;
  const actions = [...syntax(press)].filter(node => node.type === 'CallExpression' && node.callee.name === 'turn');
  expect(actions).toHaveLength(1);
  const [action] = actions[0].arguments;
  expect(action.type).toBe('ArrowFunctionExpression');
  expect([...syntax(action)].filter(node => node.type === 'ArrowFunctionExpression')).toHaveLength(1);

  const original = source.slice(action.start, action.end);
  const replacement = `(${original},${original})`;
  const seed = source.slice(0, action.start) + replacement + source.slice(action.end);
  const control = measureBodies(source), mutated = measureBodies(seed);
  expect(mutated).toEqual({ functions: control.functions + 1, bytes: control.bytes + Buffer.byteLength(original) + 3 });
  expect(bodyFailures(control, control)).toEqual([]);
  expect(bodyFailures(control, mutated)).toEqual(bodyLaws);
  console.info('TURN_STARTUP_SEED=' + JSON.stringify({ control, mutated, failures: bodyFailures(control, mutated) }));
});

async function inPage(size, mode, options, run, html = pages.get(`/${size}/${mode}/`)) {
  if (!browser?.browser.isConnected()) browser = await suiteBrowser(process.env.EXACT_STARTUP_BROWSER);
  const context = await browser.newContext(options);
  const server = site(html);
  try {
    const page = await context.newPage(), errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await run(page, server.url.href);
    expect(errors).toEqual([]);
  } finally {
    server.stop(true);
    await context.close();
  }
}

const viewMarker = 'function j0(_,k,env){return';
function captureApp(mode, label = 'First', showing = true) {
  const app = mkdtempSync(join(temp, 'capture-'));
  writeFileSync(join(app, 'app.json'), '{"name":"Captured row","app":{"id":"dev.exact.web.captured-row","name":"Captured row"}}');
  writeFileSync(join(app, 'app.contract'), `type Row = { id: number, label: string }
component App:
  state label = ${JSON.stringify(label)}
  state showing = ${showing}
  state selected = ""
  state version = 0
  derive rows = [Row(id=1, label=label)]
  action rename:
    label = "Second"
  action edit(value: string):
    label = value
  action toggle:
    showing = !showing
  action advance:
    version = version + 1
  action choose(value: string):
    selected = \`\${value}:\${version}:${viewMarker}\`
  view:
    column:
      button press=rename testId="rename":
        text "Rename"
      button press=toggle testId="toggle":
        text "Toggle"
      button press=advance testId="advance":
        text "Advance"
      input value=label input=edit change=edit aria-label="Label"
      text selected testId="selected"
      for item in rows key=item.id:
        column testId="row":
          button press=choose(item.label) testId="choose":
            text item.label
          if showing:
            text "Shown" testId="conditional"
          else:
            text "Hidden" testId="conditional"
`);
  return publish(app, mode, join(app, 'out'));
}

function staleItem(html) {
  const source = executableScript(html), nodes = [...syntax(parseAst(source))];
  const attrs = nodes.filter(node => node.type === 'ObjectExpression' && node.properties.some(property =>
    property.key?.value === 'data-testid' && property.value?.value === 'choose'));
  expect(attrs).toHaveLength(1);
  const rows = nodes.filter(node => node.type === 'ObjectExpression' && node.properties.some(property =>
    property.value === attrs[0]));
  expect(rows).toHaveLength(1);
  const press = rows[0].properties.find(property => property.key?.name === 'press').value;
  const calls = [...syntax(press)].filter(node => node.type === 'CallExpression' &&
    node.callee.type === 'ArrowFunctionExpression' && node.callee.params[0]?.name === 'p0');
  expect(calls).toHaveLength(1);
  const [{start, end}] = calls[0].arguments;
  const seeded = source.slice(0, start) + '"First"' + source.slice(end);
  expect(parseAst(seeded).body.length).toBeGreaterThan(0);
  return hook(html, '<script>' + source + '</script>', '<script>' + seeded + '</script>');
}

for (const mode of ['release', 'development']) {
  test(`${mode} keyed callbacks retain identity and read the current item and slot`, async () => {
    const read = async page => Promise.all(['choose','conditional'].map(id => page.getByTestId(id).textContent()));
    const cold = async (label, showing) => {
      const html = captureApp(mode, label, showing);
      const readings = [];
      for (const javaScriptEnabled of [false,true]) {
        await inPage('capture', mode, { javaScriptEnabled }, async (page, url) => {
          await page.goto(url);
          readings.push(await read(page));
        }, html);
      }
      expect(readings[0]).toEqual(readings[1]);
      return readings[0];
    };

    const before = await cold('First', true), after = await cold('Second', false);
    const html = captureApp(mode);
    const outcomes = [];
    for (const seed of [false, true]) {
      await inPage('capture', mode, {}, async (page, url) => {
        await page.goto(url);
        const row = page.getByTestId('row');
        await row.evaluate(node => { window.retainedRow = node; });
        expect(await read(page)).toEqual(before);
        for (const id of ['rename','advance','toggle']) await page.getByTestId(id).click();
        expect(await row.evaluate(node => node === window.retainedRow)).toBe(true);
        expect(await read(page)).toEqual(after);
        await page.getByTestId('choose').click();
        outcomes.push(await page.getByTestId('selected').textContent());
      }, seed ? staleItem(html) : html);
    }
    expect(outcomes).toEqual(['Second:1:' + viewMarker, 'First:1:' + viewMarker]);
    console.info('TURN_STARTUP_CAPTURE_SEED=' + mode + ' kept the stale item while the live slot advanced');
  }, 30000);
}

const buttons = page => page.locator('button[data-testid^=activation-]');
const rowCounts = page => buttons(page).allTextContents();
const readIds = page => buttons(page).evaluateAll(nodes => nodes.map(node => node.dataset.testid));

test('release publishes 64 distinct rows before and after activation', async () => {
  for (const javaScriptEnabled of [false, true]) {
    await inPage(64, 'release', { javaScriptEnabled }, async (page, url) => {
      expect((await page.goto(url)).ok()).toBe(true);
      expect(await readIds(page)).toEqual(ids(64));
      expect(await rowCounts(page)).toEqual(ids(64).map(() => '0'));
    });
  }
}, 30000);

for (const mode of ['release', 'development']) {
  test(`${mode} accepts every row's press and preserves all rows after a refused turn`, async () => {
    const wanted = value => rowIds.map(() => String(value));
    await inPage(8, mode, { javaScriptEnabled: false }, async (page, url) => {
      expect((await page.goto(url)).ok()).toBe(true);
      expect(await rowCounts(page)).toEqual(wanted(0));
    });
    await inPage(8, mode, {}, async (page, url) => {
      expect((await page.goto(url)).ok()).toBe(true);
      expect(await rowCounts(page)).toEqual(wanted(0));
      expect(await readIds(page)).toEqual(rowIds);

      for (const [i, id] of rowIds.entries()) {
        await page.getByTestId(id).click();
        expect(await rowCounts(page), id).toEqual(wanted(i + 1));
        if (mode === 'development') expect(await page.evaluate(() => document.body.exact.verdict)).toBe('Accepted');
      }

      await page.getByTestId('refuse').click();
      expect(await rowCounts(page)).toEqual(wanted(8));
      if (mode === 'development') expect(await page.evaluate(() => document.body.exact.verdict)).toBe('CommitRefused');
      await page.getByTestId(rowIds[0]).click();
      expect(await rowCounts(page)).toEqual(wanted(9));
    });
  }, 30000);
}

test('two mounted visits keep separate row identities for the same shared sites', async () => {
  const base = join(import.meta.dir,'8'), app = mkdtempSync(join(temp,'visits-'));
  const source = readFileSync(join(base, 'app.contract'), 'utf8');
  writeFileSync(join(app, 'app.contract'), hook(source,
    'if e.name == "home":', 'if e.name == "home" || e.name == "collection":'));
  writeFileSync(join(app,'app.json'),readFileSync(join(base,'app.json')));
  for (const mode of ['release','development']) {
    pages.set(`/visits/${mode}/`,publish(app,mode,join(app,mode)));
    await inPage('visits',mode,{},async(page,url)=>{
      await page.goto(url);
      const visible = page.locator('button[data-testid="activation-0"]:visible');
      const old = await visible.evaluate(node => node.dataset.k);
      await page.getByTestId('open').click();
      await visible.waitFor();
      const keys = await page.getByTestId('activation-0').evaluateAll(nodes=>nodes.map(n=>n.dataset.k));
      expect(keys).toHaveLength(2);
      expect(new Set(keys).size).toBe(2);
      expect(await visible.getAttribute('data-k')).not.toBe(old);
      await visible.click();
      expect(await visible.textContent()).toBe('1');
      await page.getByTestId('refuse').click();
      expect(await visible.textContent()).toBe('1');
      await page.goBack();
      await visible.waitFor();
      expect(await visible.getAttribute('data-k')).toBe(old);
      expect(await visible.textContent()).toBe('1');
    });
  }
},30000);

const independent = join(import.meta.dir, 'independent');
const selectedId = i => i === 2 ? 'independent-2-</script><script>' : `independent-${i}`;
const selectedButtons = page => page.locator('button[data-testid^=independent-]');
const selectedLabels = (first, size = 8) => [first, ...Array(size - 1).fill('Other')];
const independentSource = () => readFileSync(join(independent, 'app.contract'), 'utf8');

function hook(source, anchor, replacement) {
  expect(source.split(anchor), anchor).toHaveLength(2);
  return source.replace(anchor, () => replacement);
}

function variant(name, program, mode, fixture = independent) {
  const app = mkdtempSync(join(temp, name + '-'));
  writeFileSync(join(app, 'app.contract'), program);
  writeFileSync(join(app, 'app.json'), readFileSync(join(fixture, 'app.json')));
  return publish(app, mode, join(app, 'out'));
}

const shapeCall = 'row.action(e,row.site,row.instance)';
const initial = '  state primary = "First"';
const labelBody = '    primary = range(valid ? 0 : -1).length == 0 ? value : ""';
const doorCheck = "if((this._k??this.dataset.k)!==row.key||this.disabled||this.closest('[inert]'))return 'Dropped';";

function independentPage(size, mode, changeVersion = false) {
  const extra = Array.from({ length: size - 8 }, (_, i) =>
    `              column:\n                button press=label("Site ${i + 8}", true) testId="independent-${i + 8}":\n                  text siblings\n`,
  ).join('');
  let source = independentSource();
  if (changeVersion) {
    source = hook(source, initial, initial + '\n  derive revision = primary + "!"');
    source = hook(source, '                text "Plain"', '                text "Plain"\n              text `${revision}`');
  }
  return variant('independent', source + extra, mode);
}

async function checkBoundary(mode, html) {
  await inPage('boundary', mode, {}, async (page, url) => {
    expect((await page.goto(url)).ok()).toBe(true);
    const button = page.getByTestId(selectedId(0));
    expect(await button.evaluate(node => typeof node.onclick), 'activation').toBe('function');
    await button.click();
    expect(await selectedButtons(page).allTextContents()).toEqual(selectedLabels('const view=()=>'));
  }, html);
}

async function checkMounted(mode, html, cold, condition) {
  await inPage('mounted', mode, {}, async (page, url) => {
    expect((await page.goto(url)).ok()).toBe(true);
    await page.getByTestId(selectedId(0)).click();
    expect(await selectedButtons(page).allTextContents()).toEqual(cold);
    const target = page.getByTestId(selectedId(2));
    await target.evaluate(button => {
      window.savedPress = () => button.onclick(new MouseEvent('click', { bubbles: true }));
    });
    if (!condition || condition === 'stale key') {
      const result = await target.evaluate(button => {
        const key = button.dataset.k;
        button.dataset.k = key + '-stale';
        const result = window.savedPress();
        button.dataset.k = key;
        return result;
      });
      expect(result, 'stale key').toBe('Dropped');
      expect(await selectedButtons(page).allTextContents()).toEqual(cold);
    }
    if (!condition || condition === 'disabled button') {
      const result = await target.evaluate(button => {
        button.disabled = true;
        const result = window.savedPress();
        button.disabled = false;
        return result;
      });
      expect(result, 'disabled button').toBe('Dropped');
      expect(await selectedButtons(page).allTextContents()).toEqual(cold);
    }
    await page.getByTestId('away').click();
    expect(new URL(page.url()).pathname).toBe('/away');
    const covered = await page.getByTestId(selectedId(2)).evaluate(node => [node.isConnected, !!node.closest('[inert]')]);
    expect(covered).toEqual([true, true]);
    await page.evaluate(() => window.savedPress());
    await page.getByTestId('home').click();
    expect(new URL(page.url()).pathname).toBe('/');
    expect(await selectedButtons(page).allTextContents(), 'covered press').toEqual(cold);
    await page.getByTestId(selectedId(2)).click();
    expect(await selectedButtons(page).allTextContents()).toEqual(selectedLabels('</script><script>'));
  }, html);
}

async function changeOne(mode, size, html) {
  await inPage('independent', mode, {}, async (page, url) => {
    expect((await page.goto(url)).ok()).toBe(true);
    expect(await selectedButtons(page).allTextContents()).toEqual(selectedLabels('First', size));
    await page.getByTestId(selectedId(1)).click();
    expect(await selectedButtons(page).allTextContents(), 'refused selected press').toEqual(selectedLabels('First', size));
    if (mode === 'development') expect(await page.evaluate(() => document.body.exact.verdict)).toBe('CommitRefused');
    const changes = await page.getByTestId(selectedId(0)).evaluate(button => {
      const controls = [...document.querySelectorAll('button[data-testid^=independent-]')];
      const texts = controls.map(node => node.firstElementChild.firstChild);
      const observer = new MutationObserver(() => {});
      observer.observe(document.body, { subtree: true, characterData: true, childList: true, attributes: true });
      button.click();
      const records = observer.takeRecords();
      observer.disconnect();
      return {
        mutations: records.map(entry => [entry.type, texts.indexOf(entry.target)]),
        retained: texts.every((text, i) => controls[i].firstElementChild.firstChild === text),
      };
    });
    expect(changes).toEqual({ mutations: [['characterData', 0]], retained: true });
    expect(await selectedButtons(page).allTextContents()).toEqual(selectedLabels('Changed', size));
    if (mode === 'development') {
      expect(await page.evaluate(() => document.body.exact.verdict)).toBe('Accepted');
      expect(await page.evaluate(id => document.body.sessionHost.texts(id), selectedId(0))).toEqual(['Changed']);
    }
    await page.getByTestId(selectedId(2)).click();
    expect(await selectedButtons(page).allTextContents()).toEqual(selectedLabels('</script><script>', size));
  }, html);
}

for (const mode of ['release', 'development']) {
  test(`${mode} treats the view declaration spelling as action data`, async () => {
    const plain = '              button press=label("Plain changed", true) testId="plain":\n                text "Plain"\n';
    const sourceProgram = hook(hook(independentSource(), plain, ''), labelBody, '    primary = "const view=()=>"');
    const html = variant('boundary', sourceProgram, mode);
    expect(siteRecords(html)).toHaveLength(8);
    await checkBoundary(mode, html);
    const source = executableScript(html), marker = '"const view=()=>"';
    const afterMarker = source.indexOf(marker) + marker.length - 1;
    expect(source.split(marker)).toHaveLength(2);
    const seed = source.slice(0, afterMarker) + 'const routeDepth=[];throw Error("seed");' + source.slice(afterMarker);
    await expect(checkBoundary(mode, hook(html, source, seed))).rejects.toThrow('activation');
  }, 30000);

  test(`${mode} shared site data follows the mounted visit and matches a rebuilt snapshot`, async () => {
    const html = variant('mounted', independentSource(), mode);
    const rebuilt = variant('rebuilt', hook(independentSource(), initial, '  state primary = "Changed"'), mode);
    let cold;
    await inPage('rebuilt', mode, { javaScriptEnabled: false }, async (page, url) => {
      expect((await page.goto(url)).ok()).toBe(true);
      cold = await selectedButtons(page).allTextContents();
      expect(cold).toEqual(selectedLabels('Changed'));
    }, rebuilt);
    await checkMounted(mode, html, cold);
  }, browserCaseDeadlineMs);

  for (const [guard, failure] of [
    ["||this.closest('[inert]')", 'covered press'],
    ['(this._k??this.dataset.k)!==row.key||', 'stale key'],
    ['this.disabled||', 'disabled button'],
  ]) {
    test(`${mode} shared site detects a missing guard for ${failure}`, async () => {
      const html = variant('mounted', independentSource(), mode);
      const seeded = hook(html, doorCheck, hook(doorCheck, guard, ''));
      await expect(checkMounted(mode, seeded, selectedLabels('Changed'), failure)).rejects.toThrow(failure);
      console.info(`TURN_STARTUP_GUARD_SEED=${mode} ${failure}`);
    }, browserCaseDeadlineMs);
  }

  test(`${mode} dispatches differing literal arguments and patches the exact text node`, async () => {
    const sourceReadings = [];
    for (const size of sizes) {
      const html = independentPage(size, mode);
      sourceReadings.push(measureBodies(executableScript(html)));
      const sites = siteRecords(html);
      expect(sites.map(row => row[4])).toEqual(Array.from({ length: size }, (_, i) => selectedId(i)));
      await changeOne(mode, size, html);
      const seed = hook(html, shapeCall, 'row.action(e,shapeSites[0][0],row.instance)');
      await expect(changeOne(mode, size, seed)).rejects.toThrow('refused selected press');
    }
    if (mode === 'release') {
      console.info('TURN_INDEPENDENT_SOURCE=' + JSON.stringify(sourceReadings));
      expect(bodyFailures(...sourceReadings)).toEqual([]);
    }
  }, browserCaseDeadlineMs);
}

for (const mode of ['release', 'development']) {
  test(`${mode} refuses sharing for an action reading a visit-owned derive`, async () => {
    const source = readFileSync(join(import.meta.dir, 'owned-visit', 'app.contract'), 'utf8');
    const html = variant('owned-visit', source, mode);
    const literal = ['choose-a', 'choose-b'].reduce((program, id) => hook(
      program, `press=select(selection) testId="${id}"`, `press=select("/detail/b!") testId="${id}"`,
    ), source);
    const unowned = variant('unowned-visit', literal, mode);
    expect(siteRecords(unowned).map(row => row[4])).toEqual(['choose-a', 'choose-b']);
    expect(html).not.toContain('<script type="application/json">');
    await inPage('owned-visit', mode, {}, async (page, url) => {
      expect((await page.goto(url)).ok()).toBe(true);
      await page.getByTestId('open-a').click();
      expect(new URL(page.url()).pathname).toBe('/detail/a');
      const keys = page.getByTestId('choose-a');
      const first = await keys.getAttribute('data-k');
      await page.getByTestId('open-b').click();
      expect(new URL(page.url()).pathname).toBe('/detail/b');
      const second = page.locator('button[data-testid="choose-b"]:visible');
      expect(await keys.count()).toBe(2);
      expect(await keys.evaluateAll(nodes => new Set(nodes.map(node => node.dataset.k)).size)).toBe(2);
      expect(await keys.first().getAttribute('data-k')).toBe(first);
      const texts = page.getByTestId('visit-text');
      expect(await texts.allTextContents()).toEqual(['Initial', 'Initial']);
      await second.click();
      expect(await texts.allTextContents()).toEqual(['Initial', 'Chosen']);
      await page.goBack();
      expect(new URL(page.url()).pathname).toBe('/detail/a');
      expect(await texts.allTextContents()).toEqual(['Initial']);
      await page.getByTestId('choose-a').click();
      expect(await texts.allTextContents()).toEqual(['Chosen']);
    }, html);
  }, 30000);
}

function observeStartup() {
  const tasks = [], errors = [];
  const collect = entries => tasks.push(...entries.map(({ startTime, duration }) => ({ startTime, duration })));
  const observer = new PerformanceObserver(list => collect(list.getEntries()));
  observer.observe({ type: 'longtask', buffered: true });
  addEventListener('error', event => errors.push(event.message));
  const start = performance.now();
  addEventListener('load', () => {
    const end = performance.now();
    const buttons = [...document.querySelectorAll('button[data-testid^=activation-]')];
    const live = buttons.filter(button => typeof button.onclick === 'function').length;
    // Paint entries can arrive after the first two animation frames.
    let frames = 0;
    function report() {
      const paint = performance.getEntriesByName('first-paint')[0]?.startTime;
      if (paint === undefined && frames++ < 30) {
        requestAnimationFrame(report);
        return;
      }
      collect(observer.takeRecords());
      observer.disconnect();
      const finish = Math.max(end, paint);
      const slots = ['north', 'south'].map(id => document.querySelector(`[data-testid="${id}"]`));
      window.startupReading = {
        start, paint, end, live, errors,
        slots: slots.filter(button => typeof button?.onclick === 'function').map(button => button.textContent),
        counts: buttons.map(button => button.textContent),
        tasks: tasks.filter(task => task.startTime <= finish && task.startTime + task.duration >= start),
      };
    }
    requestAnimationFrame(() => requestAnimationFrame(report));
  }, { once: true });
}

async function readScriptTask(chrome, url) {
  const entries = [];
  let finish;
  const finished = new Promise(resolve => { finish = resolve; });
  chrome.cdp.listeners.push(event => {
    if (event.method === 'Tracing.dataCollected') entries.push(...event.params.value);
    if (event.method === 'Tracing.tracingComplete') finish();
  });
  await chrome.cdp.send('Tracing.start', {
    categories: 'devtools.timeline,v8,disabled-by-default-devtools.timeline',
    transferMode: 'ReportEvents',
  });
  return async () => {
    await chrome.cdp.send('Tracing.end');
    await finished;
    const scripts = entries.filter(e => e.name === 'EvaluateScript' && e.ph === 'X' && e.args?.data?.url === url);
    expect(scripts).toHaveLength(1);
    const [script] = scripts;
    const task = entries.filter(e => e.name === 'RunTask' && e.ph === 'X' && e.pid === script.pid &&
      e.tid === script.tid && e.ts <= script.ts && e.ts + e.dur >= script.ts + script.dur)
      .sort((a,b) => a.dur - b.dur)[0];
    expect(task).toBeDefined();
    return { script_ms: script.dur / 1000, task_ms: task.dur / 1000 };
  };
}

async function coldSample(url, trace = false) {
  const chrome = await cdpBrowser({ needs: ['perf'] });
  try {
    const { sessionId } = await chrome.page();
    const send = (method, params = {}) => chrome.cdp.send(method, params, sessionId);
    await send('Page.enable');
    await send('Emulation.setCPUThrottlingRate', { rate: 4 });
    await send('Emulation.setDeviceMetricsOverride', { width: 390, height: 844, deviceScaleFactor: 1, mobile: true });
    await send('Network.enable');
    await send('Network.emulateNetworkConditions', {
      offline: false, latency: 150, downloadThroughput: 1600 * 1000 / 8, uploadThroughput: 750 * 1000 / 8,
      connectionType: 'cellular3g',
    });
    await send('Page.addScriptToEvaluateOnNewDocument', { source: `(${observeStartup})()` });
    const scriptTask = trace ? await readScriptTask(chrome, url) : null;
    const navigation = await send('Page.navigate', { url });
    expect(navigation.errorText).toBeUndefined();
    const deadline = Date.now() + 10000;
    while (Date.now() < deadline) {
      const { result, exceptionDetails } = await send('Runtime.evaluate', {
        expression: 'window.startupReading', returnByValue: true,
      });
      if (exceptionDetails) throw Error(JSON.stringify(exceptionDetails));
      if (result.value) return scriptTask ? { ...result.value, ...await scriptTask() } : result.value;
      await Bun.sleep(20);
    }
    throw Error('The cold publication did not reach first paint and activation');
  } finally { await chrome.close(); }
}

test('release activation overlaps no task over 50 ms in five cold eight-row loads', async () => {
  const server = site(pages.get('/8/release/')), readings = [];
  try {
    for (let sample = 0; sample < 5; sample++) readings.push(await coldSample(server.url.href));
  } finally { server.stop(true); }
  console.info('TURN_STARTUP_COLD=' + JSON.stringify(readings));
  for (const reading of readings) {
    expect(reading.errors).toEqual([]);
    expect(reading.paint).toBeGreaterThan(reading.start);
    expect(reading.live).toBe(rowIds.length);
    expect(reading.counts).toEqual(rowIds.map(() => '0'));
  }
  const over = readings.flatMap(row => row.tasks).filter(task => task.duration > 50);
  // A five-load sample can meet an awaited timing bound on a shared machine.
  expect(over.length === 0 || (!strict && awaited.laws.includes(taskLaw)), JSON.stringify(readings)).toBe(true);
}, 60000);

for (const fixture of ['64', 'slots']) {
  test.skipIf(!controlPublisher)(`interleaved cold activation script tasks for ${fixture}`, async () => {
    const slots = fixture === 'slots';
    const size = 64;
    const old = publish(join(import.meta.dir, fixture), 'release', join(temp,`main-${fixture}`), controlPublisher);
    const current = slots ? publish(join(import.meta.dir, fixture), 'release', join(temp, 'slots-cold'))
      : pages.get(`/${size}/release/`);
    const measure = html => {
      const source = executableScript(html);
      return {
        ...exposureReading(fixture, source),
        executableBytes: measureBodies(source).bytes,
        brotliBytes: brotliCompressSync(source, { params: {
          [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_LGWIN]: 22,
        } }).length,
      };
    };
    const bytes = { main: measure(old), lane: measure(current) };
    if (slots) {
      expect(bytes.lane.fullSpan).toBeLessThan(bytes.main.fullSpan);
    } else {
      expect(bytes.lane.bodies).toBeLessThanOrEqual(Math.ceil(1.08 * bytes.main.bodies));
      expect(bytes.lane.executableBytes).toBeLessThanOrEqual(Math.ceil(1.08 * bytes.main.executableBytes));
    }
    const readings = { main: [], lane: [] };
    const servers = { main: site(old), lane: site(current) };
    try {
      for (let pair = 0; pair < 11; pair++) {
        for (const which of pair % 2 ? ['lane','main'] : ['main','lane']) {
          const reading = await coldSample(servers[which].url.href, true);
          expect(reading.errors).toEqual([]);
          if (slots) expect(reading.slots).toEqual(['First', 'Other']);
          else {
            expect(reading.live).toBe(size);
            expect(reading.counts).toEqual(ids(size).map(() => '0'));
          }
          readings[which].push({ script_ms: reading.script_ms, task_ms: reading.task_ms });
        }
      }
    } finally {
      for (const server of Object.values(servers)) server.stop(true);
    }
    const median = (rows, key) => rows.map(row => row[key]).sort((a,b) => a-b)[5];
    const medians = Object.fromEntries(Object.entries(readings).map(([name,rows]) =>
      [name, { script_ms: median(rows,'script_ms'), task_ms: median(rows,'task_ms') }]));
    console.info('TURN_STARTUP_COMPARISON=' + JSON.stringify({ fixture, bytes, medians, readings }));
  }, 180000);
}

function counted(html, seed) {
  const script = executableScript(html), nodes = [...syntax(parseAst(script))];
  const edits = [];
  function only(matches) {
    expect(matches).toHaveLength(1);
    return matches[0];
  }
  const body = name => only(nodes.filter(n => n.type === 'FunctionDeclaration' && n.id?.name === name)).body;
  const kept = body('kept'), patch = body('patch');
  edits.push([kept.start+1,'globalThis.rowWork && rowWork.visits++;']);
  const loop = only([...syntax(patch)].filter(n => n.type === 'ForOfStatement' &&
    n.right.name === 'rows' && n.body.type === 'BlockStatement'));
  edits.push([loop.body.start+1,'globalThis.rowWork && rowWork.patches++;']);
  if (seed) {
    const hit = only([...syntax(kept)].filter(n => n.type === 'IfStatement' &&
      [...syntax(n.consequent)].some(x => x.type === 'ReturnStatement')));
    edits.push([hit.test.start,'false&&']);
  }
  let instrumented = script;
  for (const [at,insert] of edits.sort(([a],[b]) => b-a))
    instrumented = instrumented.slice(0,at) + insert + instrumented.slice(at);
  const start = html.indexOf(script);
  return html.slice(0,start) + instrumented + html.slice(start+script.length);
}

function keptBody(source) {
  const functions = [...syntax(parseAst(source))].filter(
    n => n.type === 'FunctionDeclaration' && n.id.name === 'kept',
  );
  expect(functions).toHaveLength(1);
  return functions[0].body;
}

function callbackCreations(body) {
  return [...syntax(body)].filter(n => n.type === 'ArrowFunctionExpression'
    || (n.type === 'CallExpression' && n.callee.property?.name === 'bind'));
}

function factoryArguments(source) {
  return [...syntax(parseAst(source))].flatMap(node => {
    if (node.type !== 'CallExpression' || !['kept', 'leaf'].includes(node.callee.name)) return [];
    const factory = node.arguments[3];
    const target = factory?.type === 'CallExpression' && factory.callee.property?.name === 'bind'
      ? factory.callee.object : factory;
    return /^(j|shape)[0-9]+$/.test(target?.name) ? [factory] : [];
  });
}

function seedBoundFactory(html) {
  return editActivation(html, source => {
    // The home button is mounted under the refreshed root and its inputs
    // stay equal when the first independent row changes.
    const sites = [...syntax(parseAst(source))].filter(node => node.type === 'CallExpression' &&
      node.callee.name === 'kept' && node.arguments[0]?.value === 'n1' &&
      /^j[0-9]+$/.test(node.arguments[3]?.name));
    expect(sites, 'retained home button factory').toHaveLength(1);
    const factory = sites[0].arguments[3];
    return source.slice(0, factory.end) + '.bind(null)' + source.slice(factory.end);
  });
}

function countCacheHits(html) {
  return editActivation(html, source => {
    const body = keptBody(source);
    const hits = [...syntax(body)].filter(n => n.type === 'ReturnStatement' &&
      source.slice(n.argument.start, n.argument.end) === 'old.value');
    expect(hits).toHaveLength(1);
    const edits = [
      [body.start + 1, 'const reading=globalThis.cacheReading,allocated=reading?.argument;if(reading)delete reading.argument;'],
      [hits[0].argument.start, '(allocated!==undefined&&(reading.hits++,reading.callbacks+=allocated),'],
      [hits[0].argument.end, ')'],
    ];
    for (const factory of factoryArguments(source)) {
      const count = callbackCreations(factory).length;
      edits.push([factory.start, `(globalThis.cacheReading&&(cacheReading.argument=${count}),`], [factory.end, ')']);
    }
    for (const [at, text] of edits.sort(([a], [b]) => b - a)) {
      source = source.slice(0, at) + text + source.slice(at);
    }
    return source;
  });
}

for (const mode of ['release', 'development']) {
  test(`${mode} retained shape cache hits allocate zero callbacks`, async () => {
    const readings = [];
    for (const selection of ['flat', 'leaf', 'routed']) for (const size of sizes) {
      const routed = selection === 'routed';
      const html = routed ? independentPage(size, mode, true) : slotPage(size, selection === 'leaf', mode, 'First', false, true);
      for (const seed of routed ? [false, true] : [false]) {
        const variant = seed ? seedBoundFactory(html) : html;
        const source = executableScript(variant);
        const factories = factoryArguments(source);
        expect(factories.length).toBeGreaterThan(0);
        if (mode === 'release') {
          readings.push({ selection, size, seed, callbacks:
            [...factories, keptBody(source)].flatMap(callbackCreations).length });
        }
        await inPage('cache', mode, {}, async (page, url) => {
          expect((await page.goto(url)).ok()).toBe(true);
          const reading = await page.getByTestId(routed ? selectedId(0) : 'south').evaluate((button, dev) => {
            if (dev) globalThis.cacheReading = { hits: 0, callbacks: 0 };
            const start = performance.now();
            button.click();
            return { ...globalThis.cacheReading, ms: performance.now() - start };
          }, mode === 'development');
          expect(await page.getByTestId(routed ? selectedId(0) : 'north').textContent()).toBe(routed ? 'Changed' : 'South');
          if (mode === 'development') readings.push({ selection, size, seed, ...reading });
        }, mode === 'development' ? countCacheHits(variant) : variant);
      }
    }
    console.info('TURN_SHAPE_CACHE=' + JSON.stringify(readings));
    expect(readings.filter(reading => reading.callbacks !== 0), 'callbacks created on retained hits')
      .toEqual(readings.filter(reading => reading.seed));
    for (const { hits, callbacks, seed } of readings) {
      if (hits !== undefined) expect(hits).toBeGreaterThan(0);
      expect(callbacks).toBe(seed ? 1 : 0);
    }
  }, 30000);
}

function slotPage(size, leaf, mode, title, oneSlot = false, changeVersion = false) {
  const base = join(import.meta.dir, 'slots');
  const source = readFileSync(join(base, 'app.contract'), 'utf8').trimEnd();
  let program = hook(source, '  state title = "First"', '  state title = ' + JSON.stringify(title));
  if (!leaf) program = hook(program, '      for item in [1] key=item:\n        text title\n        text label\n', '');
  const field = oneSlot ? 'title' : 'label';
  const south = 'testId="south":\n          text ';
  if (oneSlot) program = hook(program, south + 'label', south + field);
  if (changeVersion) program = hook(program, '    title = value\n', '    title = value\n    version = version + 1\n');
  for (let row = 2; row < size; row++)
    program += `\n      column:\n        button press=choose("Site ${row}") testId="slot-${row}":\n          text ${field}`;
  return variant('slots', program + '\n', mode, base);
}

test('the scoped leaf ID discrepancy matches its awaited sequence', async () => {
  const entry = awaited['scoped-leaf-id'];
  const fixture = join(import.meta.dir, entry.fixture);
  const source = hook(readFileSync(join(fixture, 'app.contract'), 'utf8'),
    '      for item in [1] key=item:\n        text title',
    '      for item in [1, 2] key=item:\n        text title id="label" testId="scoped-label"');
  expect(entry.sequence).toEqual([
    'publish with keys 1 and 2 and id=label on the title leaf', 'open /', 'press South',
  ]);
  for (const mode of entry.modes) {
    const html = variant('scoped-leaf-id', source, mode, fixture);
    await inPage('scoped-leaf-id', mode, {}, async (page, url) => {
      expect((await page.goto(url)).ok()).toBe(true);
      const rows = page.getByTestId('scoped-label');
      const ids = () => rows.evaluateAll(nodes => nodes.map(node => node.id));
      expect(await rows.allTextContents()).toEqual(['First', 'First']);
      const initial = await ids();
      expect(initial.every(Boolean)).toBe(true);
      expect(new Set(initial).size).toBe(entry.beforeUnique);
      await page.getByTestId('south').click();
      expect(await rows.allTextContents()).toEqual(['South', 'South']);
      const refreshed = await ids();
      expect(refreshed.every(Boolean)).toBe(true);
      expect(new Set(refreshed).size).toBe(strict ? entry.expectedUnique : entry.afterUnique);
    }, html);
  }
}, 30000);

test('a site can read another compatible declared slot without adding executable source', () => {
  const small = slotPage(8,true,'release','First',true);
  const large = slotPage(64,true,'release','First');
  expect(new Set(siteRecords(small).map(row=>row[5])).size).toBe(1);
  expect(new Set(siteRecords(large).map(row=>row[5])).size).toBe(2);
  expect(measureBodies(executableScript(large))).toEqual(measureBodies(executableScript(small)));
});

for (const mode of ['release','development']) {
  test(`${mode} changes one explicit slot reader at the retained work bound`, async () => {
    for (const leaf of [false,true]) for (const size of sizes) {
      const html = slotPage(size,leaf,mode,'First'), rebuilt = slotPage(size,leaf,mode,'South');
      const read = page => page.locator('button').evaluateAll(nodes => nodes.map(n=>[n.dataset.testid,n.textContent]));
      pages.set('/slots/cold/',rebuilt);
      let cold;
      await inPage('slots','cold',{javaScriptEnabled:false},async(page,url)=>{
        await page.goto(url);
        cold=await read(page);
      });
      expect(cold.length).toBe(size);
      expect(siteRecords(html).map(row=>row[4])).toEqual(cold.map(([id])=>id));
      for (const seed of [false,true]) {
        pages.set('/slots/work/',counted(html,seed));
        await inPage('slots','work',{},async(page,url)=>{
          await page.goto(url);
          const old = await read(page);
          const work = await page.evaluate(()=>{
            const observer=new MutationObserver(()=>{});
            observer.observe(document.body,{subtree:true,characterData:true,childList:true,attributes:true});
            globalThis.rowWork={visits:0,patches:0};
            const start=performance.now();
            document.querySelector('[data-testid=south]').click();
            const ms=performance.now()-start, writes=observer.takeRecords().length;
            observer.disconnect();
            return {...rowWork,writes,ms};
          });
          const live = await read(page);
          expect(live).toEqual(cold);
          expect(live[0]).toEqual(['north','South']);
          expect(old[0]).toEqual(['north','First']);
          expect(live.slice(1)).toEqual(old.slice(1));
          if (!seed) {
            if (mode === 'development') {
              const named = await page.evaluate(() => ['north','south'].map(id => document.body.sessionHost.texts(id)));
              expect(named).toEqual([['South'],['Other']]);
            }
            // A retained reference cannot deliver a press after its node leaves the mount.
            await page.evaluate(()=> {
              const north = document.querySelector('[data-testid=north]'), parent = north.parentNode;
              north.remove();
              north.click();
              parent.append(north);
            });
            expect(await read(page)).toEqual(live);
            await page.getByTestId('north').click();
            expect((await read(page))[0]).toEqual(['north','North']);
          }
          const bound = leaf ? {visits:5, patches:3, writes:2} : {visits:size+6, patches:size+5, writes:1};
          const excess = Object.keys(bound).filter(op => work[op] > bound[op]);
          expect(excess, JSON.stringify(work)).toEqual(seed ? ['visits','patches'] : []);
          console.info('TURN_SHAPE_WORK='+JSON.stringify({mode,size,leaf,seed,...work}));
        });
      }
    }
  },60000);
}
