import assert from 'node:assert/strict';
import {afterAll, beforeAll, test} from 'bun:test';
import {mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, resolve} from 'node:path';
import {brotliCompressSync, constants} from 'node:zlib';
import {suiteBrowser} from '../../tools/browser/launch.mjs';
import {tool} from '../../tools/browser/paths.mjs';
import {parseAst} from 'rolldown/parseAst';
import {documentFor} from './routes-publication.mjs';
import {editActivation, exactlyOne, syntax} from './support/reply-script.mjs';

const root = resolve(import.meta.dir, '../..');
const manifest = readFileSync(join(root, 'apps/hello/app.json'), 'utf8');
const cli = process.env.EXACT_ROW_MARKUP_CLI ?? tool(root, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
const modes = ['release', 'development'];
const constantSuite = JSON.parse(/text ("(?:[^"\\]|\\.)*") markup/.exec(
  readFileSync(join(import.meta.dir, 'root-markup.contract'), 'utf8'))[1]);
const cases = [
  ...constantSuite.split('\n\n'), '> Quoted words\n> Second line',
  '', 'Plain text', 'Two paragraphs\n\nSecond paragraph',
  '```\n<x-row-seed> & </script>\n```', '/*control.window-children*/', '__proto__',
];
let work, browser, baker, serial = 0;

beforeAll(async () => {
  work = mkdtempSync(join(tmpdir(), 'exact-row-markup-'));
  browser = await suiteBrowser('chromium', {needs: ['bfcache']});
});
afterAll(async () => {
  await browser?.close();
  if (work) rmSync(work, {recursive: true, force: true});
});

function corpus(size, first = 0) {
  return Array.from({length: size}, (_, i) => {
    const text = cases[(first + i) % cases.length];
    return i < cases.length ? text : `${text}\n\nRow ${i}`;
  });
}

function build(source, mode, data, liveMarkdown = false) {
  const app = join(work, `case-${serial++}`);
  mkdirSync(app);
  writeFileSync(join(app, 'app.contract'), source);
  writeFileSync(join(app, 'app.json'), manifest);
  if (data) {
    const appJson = JSON.parse(manifest);
    if (liveMarkdown) appJson.web_live_markdown = true;
    appJson.rust = {module: {package: 'row-reader-data'}};
    writeFileSync(join(app, 'app.json'), JSON.stringify(appJson));
    mkdirSync(join(app, 'rust/src'), {recursive: true});
    writeFileSync(join(app, 'rust/Cargo.toml'), `[package]
name = "row-reader-data"
version = "0.1.0"
edition = "2021"
[lib]
crate-type = ["cdylib"]
[dependencies]
exact-logic-abi = {path = ${JSON.stringify(join(root, 'logic/abi'))}}
exact-data-seam = {path = ${JSON.stringify(join(root, 'data/seam'))}}
[workspace]
`);
    writeFileSync(join(app, 'rust/src/lib.rs'), data);
  }
  const out = join(app, 'site');
  if (data) baker ??= process.env.EXACT_WEB_BAKE ?? tool(root, 'exact-web-bake');
  const result = Bun.spawnSync([cli, '--static-web', 'build', app, '--out', out, '--json',
    ...(mode === 'development' ? ['--dev'] : [])], {
    cwd: root, env: data ? {...process.env, EXACT_WEB_BAKE: baker} : process.env,
  });
  return {out, result};
}

function publish(source, mode, data) {
  const {out, result} = build(source, mode, data);
  assert.equal(result.exitCode, 0, result.stdout.toString() + result.stderr.toString());
  const read = (dir, prefix = '') => readdirSync(dir, {withFileTypes: true}).flatMap(entry =>
    entry.isDirectory() ? read(join(dir, entry.name), prefix + entry.name + '/')
      : [[prefix + entry.name, readFileSync(join(dir, entry.name), 'utf8')]]);
  const files = new Map(read(out));
  files.regions = JSON.parse(result.stdout).result.regions;
  return files;
}

function serve(files, onRequest = () => {}) {
  const routes = JSON.parse(files.get('routes.json') ?? 'null');
  return Bun.serve({hostname: '127.0.0.1', port: 0, async fetch(request) {
    const {pathname} = new URL(request.url);
    const path = pathname.slice(1);
    await onRequest(path);
    const document = Array.isArray(routes) ? documentFor(routes, pathname).document
      : routes?.[pathname];
    const file = files.has(path) ? path : document ?? (path ? path + '/index.html' : 'index.html');
    const body = files.get(file);
    return new Response(body ?? '', {status: body === undefined ? 404 : 200,
      headers: {'content-type': file.endsWith('.js') ? 'text/javascript' : 'text/html'}});
  }});
}

const compression = {params: {[constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_LGWIN]: 22}};
function bytes(text) {
  return [Buffer.byteLength(text), brotliCompressSync(Buffer.from(text), compression).length];
}
function checkBytes(files, isStatic = false) {
  for (const [name, body] of files) {
    assert.doesNotMatch(name, /\.wasm(?:$|\?)/, 'published reader parser asset');
    if (!/\.(html|js)$/.test(name)) continue;
    if (isStatic) assert.doesNotMatch(body, /<script(?:[ >])/i, 'static rows added a script');
  }
}

function withIndex(files, transform) {
  const seeded = new Map(files);
  const html = files.get('index.html');
  const result = transform(html);
  assert.notEqual(result, html, 'seed must change the document');
  seeded.set('index.html', result);
  return seeded;
}
function once(html, from, to) {
  const split = html.split(from);
  assert.equal(split.length, 2, `seed requires one anchor ${from}`);
  return split.join(to);
}

async function open(files, activate, run, onRequest, setup, path = '/') {
  const server = serve(files, onRequest);
  const page = await browser.newPage({javaScriptEnabled: activate});
  const errors = [];
  page.on('pageerror', error => errors.push(String(error)));
  try {
    await setup?.(page);
    await page.goto(new URL(path, server.url).href);
    const result = await run(page);
    assert.deepEqual(errors, [], 'published page errors');
    return result;
  } finally {
    await page.context().close();
    server.stop(true);
  }
}

const shape = 'type Block = { secret: string, id: number, source: string, extra: string }\ntype Document = { title: string, blocks: Block[], secret: string }\n';
const declaration = '  resource doc = document() as shape Document\n';
const rowSecret = 'UNREAD_ROW_912B';
const extraSecret = 'UNREAD_ROW_EXTRA_A101';
const answerSecret = 'UNREAD_ANSWER_C30F';
const title = 'Baked title';
function answer(rows) {
  return `use exact_data_seam::{DataError, DataSource, Value};
struct Reader;
impl DataSource for Reader {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        match source {
            "document" => answer(args, &[&["title", "blocks", "secret"], &["secret", "id", "source", "extra"]], || {
                Value::record(vec![Value::str("${title}"), Value::list(vec![${rows.map((text, id) => `Value::record(vec![Value::str("${rowSecret}"), Value::Number(${id}.0), Value::str(${JSON.stringify(text)}), Value::str("${extraSecret}")])`).join(',')}]), Value::str("${answerSecret}")])
            }),
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}
fn answer(args: &[Value], orders: &[&[&str]], get: impl FnOnce() -> Value) -> Result<Value, DataError> {
    if !args.is_empty() {
        return Err(DataError::BadArguments("expected no arguments".into()));
    }
    let orders = orders.iter().map(|fields| {
        Value::list(fields.iter().copied().map(Value::str).collect())
    }).collect();
    Ok(Value::record(vec![Value::list(orders), get()]))
}
exact_logic_abi::export!(Reader, Reader, stateless);
`;
}
function fixture(rows, {constant = false, live = false, count = 0, scroller = false,
  routed = false, tabs = false, titleReader = false, hasReader = true, viewport = false} = {}) {
  const ports = scroller ? 'scroll height=288' : 'column';
  const indent = routed ? '        ' : '      ';
  const routes = !routed ? '' : tabs
    ? 'routes nav:\n  tab home "/" render=build:\n    detail "/detail" render=request\n  tab extra "/extra" render=build\n  notfound render=build\n'
    : 'routes nav:\n  home "/" render=build\n  detail "/detail" render=request\n  notfound render=build\n';
  return routes + shape + (viewport ? 'type Window = { width: number }\n' : '')
    + 'component Reader:\n' + (!constant && (hasReader || titleReader) ? declaration : '')
    + (viewport ? '  resource viewport = exactViewport() as shape Window\n' : '')
    + (live ? `  state n = ${count}\n  action advance:\n    n = n + 1\n  action refuse(by: number):\n    n = n / by\n` : '')
    + (live && !routed ? '  task idle when false:\n    after(1000, advance)\n' : '')
    + (routed ? '  action follow(url: string):\n    nav = go(nav, url)\n' : '')
    + '  view:\n    main' + (routed ? ' navigationKey=`${top(nav).id}` navigate=follow:' : ':') + '\n'
    + (live ? '      button press=advance testId="advance":\n        text `${n}`\n      button press=refuse(0) testId="refuse":\n        text "Refuse"\n' : '')
    + (titleReader ? '      text doc.title testId="title"\n' : '')
    + (viewport ? '      text `${viewport.width}`\n' : '')
    + (routed ? '      if top(nav).name != "home":\n        text "Details" testId="destination"\n      else:\n' : '')
    + `${indent}${ports} testId="port":\n`
    + (hasReader ? constant ? rows.map((text, id) =>
      `${indent}  text ${JSON.stringify(text)} markup="markdown" testId="block"\n`).join('')
      : `${indent}  for block in doc.blocks key=block.id:\n${indent}    text block.source markup="markdown" testId="block"\n`
      : `${indent}  text "Home"\n`);
}

test('the live opt-in cannot discard a baked Markdown row sibling', () => {
  const rows = ['**Hello**'];
  const source = fixture(rows).replace('text block.source', 'text "Label"\n          text block.source');
  const {result} = build(source, 'release', answer(rows), true);
  assert.equal(result.exitCode, 1);
  assert.match(result.stdout.toString(), /extended row needs a live resource/);
}, 120000);

async function readRows(page) {
  return page.evaluate(() => {
    function read(node) {
      if (node.nodeType === Node.TEXT_NODE) return node.data;
      const attrs = [...node.attributes].filter(attr => attr.name !== 'data-k')
        .map(attr => [attr.name, attr.value]).sort();
      return [node.localName, attrs, [...node.childNodes].map(read)];
    }
    return [...document.querySelectorAll('[data-testid="block"]')]
      .filter(node => !node.closest('[inert]')).map(node =>
        [node.dataset.testid, [...node.childNodes].map(read)]);
  });
}
function sameRows(actual, reference, size) {
  assert.equal(actual.length, size, 'reader row count');
  assert.deepEqual(actual, reference, 'ordered reader child trees');
}

async function quiet(page, seed) {
  await page.evaluate(seed => {
    const root = document.body;
    const list = root.querySelector('[data-testid=port]');
    const selector = '[data-testid="block"]';
    const rows = [...list.querySelectorAll(selector)];
    const writes = [];
    const observer = new MutationObserver(records => {
      for (const record of records) {
        const changed = [...record.addedNodes, ...record.removedNodes];
        if (list.contains(record.target) ||
            changed.some(node => list.contains(node) || node.contains(list))) writes.push(record);
      }
    });
    observer.observe(root, {subtree: true, attributes: true, characterData: true, childList: true});
    if (seed) root.querySelector('[data-testid=advance]').addEventListener('click', () => {
      const {parentNode, nextSibling} = list;
      list.remove();
      parentNode.insertBefore(list, nextSibling);
    });
    window.readChanges = () => {
      const current = root.querySelector('[data-testid=port]');
      const next = [...current.querySelectorAll(selector)];
      return {writes: writes.length, list: current === list, rows: rows.length === next.length && rows.every((row, i) => row === next[i])};
    };
  }, seed);
  const start = performance.now();
  await page.getByTestId('advance').click();
  await page.getByTestId('advance').getByText('1', {exact: true}).waitFor();
  const found = await page.evaluate(() => window.readChanges());
  assert.deepEqual(found, {writes: 0, list: true, rows: true}, 'quiet turn preserves list and row identities');
  return {...found, elapsed_ms: +(performance.now() - start).toFixed(2)};
}

function countRows(page, repeat = false) {
  return page.addInitScript(repeat => {
    const flatMap = Array.prototype.flatMap;
    let visits = 0;
    Array.prototype.flatMap = function(callback, ...args) {
      const first = this[0];
      const children = Array.isArray(first) && first[1];
      if (!Array.isArray(children) || !/^m\d+-\d+$/.test(children[0]?.key)) {
        return flatMap.call(this, callback, ...args);
      }
      return flatMap.call(this, function(...row) {
        if (repeat) {
          visits += 2;
          callback.apply(this, row);
          callback.apply(this, row);
        }
        visits++;
        return callback.apply(this, row);
      }, ...args);
    };
    window.readerVisits = () => visits;
  }, repeat);
}

async function rowVisits(page) {
  return page.evaluate(() => window.readerVisits());
}

function readerVisitBound(visits, size, traversals) {
  assert.ok(visits <= size * traversals,
    `reader visited ${visits} rows, limit ${size * traversals} across ${traversals} traversals`);
}

function noDeliveredValue(files, value) {
  for (const [name, body] of files) assert.ok(!body.includes(value), `unread answer bytes in ${name}: ${value}`);
}

async function executable(files) {
  const scripts = [...files].filter(([name]) => name.endsWith('.js')).map(([name, body]) => [name, parseAst(body)]);
  const html = [...files].filter(([name]) => name.endsWith('.html'));
  const page = await browser.newPage({javaScriptEnabled: false});
  try {
    const elements = await page.evaluate(html => html.flatMap(([name, body]) => {
      const document = new DOMParser().parseFromString(body, 'text/html');
      return [...document.querySelectorAll('*')].flatMap(node => {
        const attrs = [...node.attributes].map(attr => [attr.name, attr.value]);
        if (node.localName === 'script' && !['application/json', 'importmap'].includes(node.type)) {
          return [{name, code: node.textContent, attrs}];
        }
        return attrs.filter(([name, value]) => name.startsWith('on') ||
          /^(?:href|src|xlink:href|action|formaction)$/.test(name) && /^\s*javascript:/i.test(value))
          .map(attr => ({name, tag: node.localName, attr}));
      });
    }), html);
    return scripts.concat(elements.map(({code, ...element}) =>
      code === undefined ? element : {...element, ast: parseAst(code)}));
  } finally {
    await page.context().close();
  }
}

const hookStrings = [
  'const saved=snapshot();',
  'function cacheRefuse(){',
  'turn.error=error;}return verdict;}',
  'cache.delete(key.slice(2));',
  'rows.flatMap(v=>{',
  "if(fresh&&row.tag==='input'&&node.selectionEnd)node.selectionEnd=0;",
  '$image(',
  "'data-symbol':",
  'else patch(node,row.children);',
  'document.createElement(row.tag)',
  'if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);',
];

test('authored Markdown can contain the publisher hook text', async () => {
  const rows = hookStrings.map(hook => `\`\`\`\n${hook}\n\`\`\``);
  for (const mode of modes) {
    const site = publish(fixture(rows, {viewport: true, routed: true}), mode, answer(rows));
    await open(site, true, async page => {
      assert.deepEqual(await page.getByTestId('block').allTextContents(), hookStrings);
    });
  }
}, 120000);

function functionCount(node) {
  if (!node || typeof node !== 'object') return 0;
  return Number(/^(?:ArrowFunctionExpression|FunctionExpression|FunctionDeclaration)$/.test(node.type))
    + Object.values(node).reduce((sum, child) => sum + functionCount(child), 0);
}

function inventory(files) {
  return [...files.keys()].map(name => name.replace(/^regions\/[\w-]{43}\.js$/, 'regions/*.js')).sort();
}

function withoutReaderData(node) {
  if (Array.isArray(node)) return node.map(withoutReaderData).filter(value => value !== undefined);
  if (!node || typeof node !== 'object') return node;
  const name = node.id?.name ?? node.declarations?.[0]?.id?.name ?? '';
  if (/^rowMarkdown\d+$/.test(name)) {
    const init = node.declarations[0].init;
    assert.equal(init.type, 'ArrayExpression', 'row table is an array');
    assert.ok([...syntax(init)].every(field =>
      ['ArrayExpression', 'ObjectExpression', 'Property', 'Identifier', 'Literal'].includes(field.type)),
    'reader table contains executable code');
    return undefined;
  }
  if (node.type === 'VariableDeclarator' && ['hostSites', 'hostStyles'].includes(name)) {
    node = {...node, init: null};
  }
  if (node.type === 'CallExpression' && node.callee.name === 'each') {
    assert.ok(['ArrayExpression', 'Identifier'].includes(node.arguments[0].type),
      'keyed loop receives its rows as data');
    node = {...node, arguments: [null, ...node.arguments.slice(1)]};
  }
  if (node.type === 'Property' && node.key.name === 'children') {
    const value = node.value;
    const markdown = value.type === 'ArrayExpression' && value.elements[0]?.properties?.some(prop =>
      prop.key.name === 'key' && String(prop.value.left?.value).startsWith('m'));
    if (markdown || value.type === 'MemberExpression' && value.property.value === 1) {
      node = {...node, value: null};
    }
  }
  return Object.fromEntries(Object.entries(node).filter(([key]) => !['start', 'end', 'raw'].includes(key))
    .map(([key, value]) => [key, withoutReaderData(value)]));
}

async function sameLiveCode(actual, control) {
  assert.deepEqual(inventory(actual), inventory(control), 'reader changes the asset inventory');
  const code = async files => (await executable(files)).map(withoutReaderData);
  const [found, expected] = await Promise.all([code(actual), code(control)]);
  assert.ok(functionCount(expected) > 0, 'constant control ships live code');
  assert.deepEqual(found, expected, 'reader changes executable code outside its row data');
}

test('a live reader and a live constant Markdown loop ship the same executable code', async () => {
  const rows = ['**Visible answer**'];
  const reader = fixture(rows, {live: true});
  const constant = 'type Key = { id: number }\n' + once(once(once(reader, declaration, ''),
    'in doc.blocks', 'in [Key(id=0)]'), 'text block.source', 'text "**Visible answer**"');
  for (const mode of modes) {
    const files = publish(reader, mode, answer(rows));
    const control = publish(constant, mode);
    checkBytes(files);
    await sameLiveCode(files, control);
    const renamed = withIndex(files, html => editActivation(html, nodes => {
      exactlyOne(nodes.filter(node => node.type === 'FunctionDeclaration' && node.id.name === 'patch'), 'patch helper');
      return nodes.filter(node => node.type === 'Identifier' && node.name === 'patch')
        .map(node => [node.start, node.end, 'renamedPatch']);
    }));
    await assert.rejects(() => sameLiveCode(renamed, control), /reader changes executable code outside its row data/);
    sameRows(await open(files, true, readRows), await open(control, true, readRows), rows.length);
    sameRows(await open(renamed, true, readRows), await open(control, true, readRows), rows.length);
  }
}, 120000);

function assertConstantCount(small, large) {
  assert.equal(large, small, 'parsed function count grows with reader rows');
}

test('live Markdown row count changes data only', async () => {
  const readings = [];
  for (const mode of modes) {
    const counts = [];
    let site;
    const start = performance.now();
    for (const size of [8, 64]) {
      const rows = corpus(size);
      site = publish(fixture(rows, {routed: true, live: true}), mode, answer(rows));
      counts.push(functionCount(await executable(site)));
    }
    assert.ok(counts[0] > 0, 'the reader has a live renderer');
    readings.push(counts);
    const seed = withIndex(site, html => once(html, '</body>', '<script>(()=>{})()</script></body>'));
    const seededCount = functionCount(await executable(seed));
    assert.equal(seededCount, counts[1] + 1, 'seed adds one parsed function');
    assert.throws(() => assertConstantCount(counts[1], seededCount),
      /parsed function count grows with reader rows/);
    console.info('ROW_MARKUP_FUNCTIONS', JSON.stringify({mode, counts, elapsed_ms: performance.now() - start}));
  }
  for (const counts of readings) assertConstantCount(...counts);
}, 120000);

test('ordinary release emits the constant reader document with zero requests or executable bytes', async () => {
  const rows = corpus(155);
  for (const mode of modes) {
    const files = publish(fixture(rows), mode, answer(rows));
    const reference = publish(fixture(rows, {constant: true}), mode);
    checkBytes(files, mode === 'release');
    noDeliveredValue(files, rowSecret);
    noDeliveredValue(files, extraSecret);
    noDeliveredValue(files, answerSecret);
    noDeliveredValue(files, '**Bold**');
    const requests = [];
    const recordRequests = page => page.on('request', request => requests.push(request.resourceType()));
    const expected = await open(reference, false, readRows);
    for (const active of [false, true]) {
      sameRows(await open(files, active, readRows, undefined, recordRequests), expected, rows.length);
    }
    assert.deepEqual(requests, ['document', 'document']);
    if (mode === 'release') {
      const referenceCode = await executable(reference);
      assert.deepEqual(await executable(files), referenceCode);
      assert.deepEqual(referenceCode, []);
      const seed = withIndex(files, html => once(html, '<main>', '<main onclick="return false">'));
      assert.notDeepEqual(await executable(seed), referenceCode, 'executable attribute seed');
      await assert.rejects(() => open(files, false, async page => {
        await page.getByTestId('block').first().evaluate(node => node.after(node.cloneNode(true)));
        sameRows(await readRows(page), expected, rows.length);
      }), /reader row count/);
      await assert.rejects(() => open(files, false, async page => {
        await page.getByTestId('block').first().evaluate(node => node.parentElement.appendChild(node));
        sameRows(await readRows(page), expected, rows.length);
      }), /ordered reader child trees/);

    }
  }
}, 180000);

test('Duo Lab’s own document and its constant equivalent publish the same reader', async () => {
  const app = join(root, 'apps/duo-lab');
  const data = readFileSync(join(app, 'rust/src/lib.rs'), 'utf8');
  const authored = readFileSync(join(app, 'app.contract'), 'utf8');
  const row = exactlyOne(authored.split('\n').filter(line =>
    line.trimStart().startsWith('text block.text markup="markdown"')), 'Duo Lab document row').trimStart();
  const read = '      for block in doc.blocks key=block.id:\n        ' + row + ' testId="block"\n';
  const declarations = 'type Window = { width: number }\ntype Block = { id: number, text: string }\ntype Document = { blocks: Block[] }\n';
  const beforeView = 'routes nav:\n  home "/" render=build\n  detail "/detail" render=request\n'
    + declarations + 'component Reader:\n'
    + '  resource viewport = exactViewport() as shape Window\n';
  const view = '  action goTo(url: string):\n    nav = go(nav, url)\n'
    + '  view:\n    main navigationKey=`${top(nav).id}` navigate=goTo:\n'
    + '      text `${viewport.width}`\n';
  const reader = beforeView + declaration + view;
  const plain = publish(reader + once(read, ' markup="markdown"', ''), 'release', data);
  const rows = await open(plain, false, page => page.getByTestId('block').allTextContents());
  assert.equal(rows.length, 155);
  const constant = beforeView + view + rows.map(text =>
    '      ' + once(row, 'block.text', JSON.stringify(text)) + ' testId="block"\n').join('');
  for (const mode of modes) {
    const baked = publish(reader + read, mode, data);
    const control = publish(constant, mode);
    sameRows(await open(baked, true, readRows), await open(control, false, readRows), rows.length);
    const count = files => ({
      document: bytes(files.get('index.html')),
      publication: [...files.values()].map(bytes).reduce(([raw, brotli], [r, b]) => [raw + r, brotli + b], [0, 0]),
    });
    console.info('DUO_DOCUMENT_BYTES', JSON.stringify({mode, baked: count(baked), constant: count(control)}));
  }
}, 120000);

test('the reader never delivers either unread field and leaves the ordinary title binding alone', async () => {
  const rows = ['**Visible answer**'];
  for (const mode of modes) {
    const site = publish(fixture(rows, {live: true}), mode, answer(rows));
    noDeliveredValue(site, rowSecret);
    noDeliveredValue(site, extraSecret);
    noDeliveredValue(site, answerSecret);
    noDeliveredValue(site, rows[0]);
    assert.throws(() => noDeliveredValue(new Map([...site, ['seed.js', rowSecret]]), rowSecret), /unread answer bytes in seed.js/);
    const ordinary = publish(fixture(rows, {live: true, hasReader: false, titleReader: true}), mode, answer(rows));
    const both = publish(fixture(rows, {live: true, titleReader: true}), mode, answer(rows));
    const shipped = {};
    for (const value of [rowSecret, extraSecret, answerSecret, rows[0]]) {
      const occurrences = files => [...files].flatMap(([name, body]) => {
        const count = body.split(value).length - 1;
        return count ? [[name, count]] : [];
      });
      shipped[value] = occurrences(ordinary);
      assert.deepEqual(occurrences(both), shipped[value], 'reader adds no copy of ordinary binding data');
    }
    console.info('ORDINARY_TITLE_BINDING', JSON.stringify({mode, shipped}));
    await open(both, true, async page => {
      assert.equal(await page.getByTestId('title').textContent(), title);
      assert.equal(await page.getByTestId('block').textContent(), 'Visible answer');
    });
  }
}, 120000);

test('quiet and refused turns preserve the same children and DOM identities in both modes', async () => {
  for (const mode of modes) for (const size of [8, 64]) for (const scroller of [false, true]) {
    const rows = corpus(size);
    const options = {live: true, scroller};
    const site = publish(fixture(rows, options), mode, answer(rows));
    const rebuilt = publish(fixture(rows, {...options, count: 1}), mode, answer(rows));
    const expected = await open(rebuilt, false, readRows);
    const cost = await open(site, true, async page => {
      sameRows(await readRows(page), expected, size);
      const before = mode === 'development' ? await rowVisits(page) : undefined;
      if (before !== undefined) {
        assert.ok(before >= size, 'activation visits the admitted rows');
        readerVisitBound(before, size, 2);
      }
      const cost = await quiet(page);
      await page.getByTestId('refuse').click();
      assert.equal(await page.getByTestId('advance').textContent(), '1');
      assert.deepEqual(await page.evaluate(() => window.readChanges()), {writes: 0, list: true, rows: true});
      sameRows(await readRows(page), expected, size);
      if (before !== undefined) {
        cost.activationVisits = before;
        cost.turnVisits = await rowVisits(page) - before;
        assert.equal(cost.turnVisits, 0, 'unchanged reader work across accepted and refused turns');
      }
      return cost;
    }, undefined, mode === 'development' ? countRows : undefined);
    if (mode === 'development' && size === 8 && !scroller) {
      await assert.rejects(
        () => open(site, true, async page => readerVisitBound(await rowVisits(page), size, 2), undefined,
          page => countRows(page, true)),
        /reader visited \d+ rows, limit 16 across 2 traversals/);
    }
    if (size === 8 && !scroller) {
      await assert.rejects(() => open(site, true, page => quiet(page, true)), /quiet turn preserves list and row identities/);
    }
    console.info('ROW_MARKUP_TURN', JSON.stringify({mode, size, scroller, cost}));
  }
}, 180000);

test('a development document mounts its reader again after in-document navigation', async () => {
  for (const tabs of [false, true]) for (const size of [8, 64]) {
    const rows = ['[Open details](/detail)', ...corpus(size - 1)];
    const site = publish(fixture(rows, {routed: true, live: true, tabs}), 'development', answer(rows));
    const expected = await open(site, false, readRows);
    await open(site, true, async page => {
      await page.evaluate(() => { window.readerVisit = true; });
      sameRows(await readRows(page), expected, size);
      await page.getByRole('link', {name: 'Open details'}).click();
      await page.getByTestId('destination').waitFor();
      assert.equal(new URL(page.url()).pathname, '/detail');
      assert.equal(await page.evaluate(() => window.readerVisit), true);
      assert.deepEqual(await readRows(page), []);
      await page.goBack();
      await page.getByTestId('block').first().waitFor();
      assert.equal(await page.evaluate(() => window.readerVisit), true);
      sameRows(await readRows(page), expected, size);
    });
  }
}, 120000);

function unrelatedRouteBytes(mode) {
  const rows = corpus(8);
  const options = {routed: true, tabs: true};
  const site = publish(fixture(rows, options), mode, answer(rows));
  const plain = publish(fixture(rows, {...options, hasReader: false}), mode);
  const entry = 'extra/index.html';
  assert.ok(site.has(entry) && plain.has(entry), 'both publications expose the unrelated route');
  return [site.get(entry), plain.get(entry)];
}

function sameRouteBytes(actual, expected) {
  const first = [...actual].findIndex((byte, index) => byte !== expected[index]);
  assert.ok(actual === expected, `unrelated route bytes differ at ${first} (${actual.length} vs ${expected.length})`);
}

test('an unrelated release route preserves its emitted bytes', () => {
  sameRouteBytes(...unrelatedRouteBytes('release'));
}, 120000);

test('a development plan delivers its reader data once in each entry', () => {
  const marker = 'Document table appears once';
  const rows = [marker, ...corpus(7)];
  const files = publish(fixture(rows, {routed: true, tabs: true}), 'development', answer(rows));
  assert.ok(files.has('extra/index.html'), 'publication exposes an unrelated route');
  for (const [name, html] of files) {
    if (!name.endsWith('.html')) continue;
    const scripts = [...html.matchAll(/<script(?: [^>]*)?>([\s\S]*?)<\/script>/g)].map(match => match[1]);
    assert.equal(scripts.join('').split(marker).length - 1, 1, `${name} has one reader data copy`);
  }
}, 120000);

test('a reader mounts in a routed stack entry with the same children as cold publication', async () => {
  const rows = corpus(8);
  const source = 'routes nav:\n  tab home "/" render=build:\n    detail "/detail" render=build\n  tab extra "/extra" render=build\n  notfound render=build\n'
    + shape + 'component Reader:\n' + declaration
    + '  action follow(url: string):\n    nav = go(nav, url)\n'
    + '  action showReader:\n    nav = push(nav, path("detail"))\n'
    + '  view:\n    main navigationKey=`${top(nav).id}` navigate=follow:\n'
    + '      for tab in nav.tabs key=tab.name:\n'
    + '        for entry in tab.stack key=entry.id:\n'
    + '          column navigationKey=`${entry.id}`:\n'
    + '            if entry.name == "home":\n'
    + '              button press=showReader:\n                text "Show reader"\n'
    + '            if entry.name == "detail":\n'
    + '              for block in doc.blocks key=block.id:\n'
    + '                text block.source markup="markdown" testId="block"\n';
  for (const mode of modes) {
    const files = publish(source, mode, answer(rows));
    const expected = await open(files, false, readRows, undefined, undefined, '/detail');
    await open(files, true, async page => {
      await page.evaluate(() => { window.readerVisit = true; });
      assert.deepEqual(await readRows(page), []);
      await page.getByRole('button', {name: 'Show reader'}).click();
      await page.getByTestId('block').first().waitFor();
      assert.equal(await page.evaluate(() => window.readerVisit), true, 'mount stays in the current document');
      sameRows(await readRows(page), expected, rows.length);
    });
  }
}, 120000);

test('a button mounts and retires a standalone Markdown reader', async () => {
  const rows = corpus(8);
  const idle = '  task idle when false:\n    after(1000, advance)\n';
  const source = once(fixture(rows, {live: true}), idle, '');
  const port = '      column testId="port":';
  const reader = source.slice(source.indexOf(port)).trimEnd();
  const guarded = once(source, reader, '      if n == 1:\n' +
    reader.split('\n').map(line => '  ' + line).join('\n'));
  const control = publish(fixture(rows, {constant: true}), 'release');
  const expected = await open(control, false, readRows);
  for (const mode of modes) {
    const files = publish(guarded, mode, answer(rows));
    await open(files, true, async page => {
      const advance = page.getByTestId('advance');
      assert.deepEqual(await readRows(page), []);
      await advance.click();
      await page.getByTestId('block').first().waitFor();
      sameRows(await readRows(page), expected, rows.length);
      await advance.click();
      await page.getByTestId('port').waitFor({state: 'detached'});
      assert.deepEqual(await readRows(page), []);
    });
  }
}, 120000);

test('a superseded release navigation keeps the current reader and history record', async () => {
  const rows = ['[Open details](/detail)', ...corpus(7)];
  const files = publish(fixture(rows, {routed: true, live: true}), 'release', answer(rows));
  const destination = files.regions?.templates.detail?.slice(1);
  assert.ok(destination, 'publication provides a deferred detail template');
  const fetched = Promise.withResolvers();
  const proceed = Promise.withResolvers();
  try {
    await open(files, true, async page => {
      const initial = await readRows(page);
      const record = await page.evaluate(() => navigation.currentEntry.getState());
      await page.evaluate(() => {
        const attempt = navigation.navigate('/detail');
        attempt.committed.catch(() => {});
        window.abortedReaderVisit = attempt.finished.then(() => 'Committed', error => error.name);
      });
      await fetched.promise;
      await page.evaluate(() => navigation.navigate('#reader', {history: 'replace'}).finished.then(() => null));
      assert.equal(await page.evaluate(() => window.abortedReaderVisit), 'AbortError');
      assert.equal(new URL(page.url()).pathname, '/');
      assert.equal(new URL(page.url()).hash, '#reader');
      assert.deepEqual(await page.evaluate(() => navigation.currentEntry.getState()), record);
      sameRows(await readRows(page), initial, rows.length);
    }, path => {
      if (path !== destination) return;
      fetched.resolve();
      return proceed.promise;
    });
  } finally {
    proceed.resolve();
  }
}, 30000);

test('a primary press on a release row link warms its template before release', async () => {
  const rows = ['[Open details](/detail)', ...corpus(7)];
  const files = publish(fixture(rows, {routed: true, live: true}), 'release', answer(rows));
  const destination = files.regions?.templates.detail;
  assert.ok(destination, 'publication provides a deferred detail template');
  for (const inert of [false, true]) {
    await open(files, true, async page => {
      const link = page.getByRole('link', {name: 'Open details'});
      const {x, y, width, height} = await link.boundingBox();
      if (inert) await link.evaluate(node => { node.inert = true; });
      const requested = page.waitForRequest(request => new URL(request.url()).pathname === destination,
        {timeout: inert ? 500 : 5000}).then(() => true, error => {
        if (error.name === 'TimeoutError') return false;
        throw error;
      });
      await page.mouse.move(x + width / 2, y + height / 2);
      await page.mouse.down({button: 'left'});
      try {
        assert.equal(await requested, !inert, 'template request while the primary button is held');
        assert.equal(new URL(page.url()).pathname, '/', 'press leaves navigation to the click');
      } finally {
        await page.mouse.move(0, 0);
        await page.mouse.up({button: 'left'});
      }
    });
  }
}, 30000);
