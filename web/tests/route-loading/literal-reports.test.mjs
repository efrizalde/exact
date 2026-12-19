import assert from 'node:assert/strict';
import {afterAll, beforeAll, test} from 'bun:test';
import {mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {join, resolve} from 'node:path';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';
import {flattenedSource, literalSource} from './admission-fixtures.mjs';
import {assertControlPublication, byteReport, compareLiteralPublication} from './publication-bytes.mjs';
import {clickRoute, inBrowser, publicationCLI, publishLiteral, wrapChunk, writeChunk} from './literal-browser.mjs';

const root = resolve(import.meta.dir, '../../..');
const control = process.env.EXACT_ROUTE_LOADING_MAIN;
let work, browser, cli;

beforeAll(async () => {
  cli = await publicationCLI();
  work = mkdtempSync(join(root, 'target/literal-reports-'));
  browser = await suiteBrowser('chromium');
  assert.ok(browser);
}, 120000);
afterAll(async () => {
  await browser?.close();
  if (work) rmSync(work, {recursive: true, force: true});
});

const count = `        button press=increment testId="increment"
          text x.toString() testId="count"`;
const onward = (name, id) => `        link href=path("${name}") testId="${id}"
          text "Go ${id}"`;
const home = onward('home', 'home');
const item = onward('item', 'open');
const base = ({state = '', actions = '', derive = '', opening = count, detail = '', forward = true,
  effect = '', viewport = '', third = '', path = '/b'} = {}) => `routes nav
  home "/" render=build
    item "${path}" render=build
${third ? `    ${third} "/c" render=build\n` : ''}component App
  state x = 0
${state}${derive}${viewport}  action increment
    x = x + 1
${actions}${forward ? `  action follow(url: string)
${effect}    nav = go(nav, url)
` : ''}  view
    column${forward ? ' navigationKey=top(nav).id.toString() navigate=follow' : ''}
      if top(nav).name == "home"
        text "Home" testId="root"
${opening}
      if top(nav).name == "item"
        text "Item" testId="item"
${detail}
${third ? `        link href=path("${third}") testId="third"
          text "Third"
      if top(nav).name == "${third}"
        text "Third page" testId="third-page"
` : ''}`;

let builds = 0;
function build(source, executable, dev = false) {
  return publishLiteral(work, 'app-' + builds++, source, executable, dev);
}
async function read(source, name, mode, journey, expected, options) {
  const reference = control && build(source, control);
  if (reference) {
    const reading = await inBrowser(browser, reference, mode, journey, options);
    assert.deepEqual(reading, expected, name + ' main');
  }
  const publication = build(source, cli);
  assert.equal(publication.ok, true, JSON.stringify(publication.findings));
  if (options?.admitted !== undefined) assert.equal(!!publication.regions, options.admitted, name + ' admission');
  if (reference && options?.admitted === false) {
    assertControlPublication(name, reference.out, publication.out);
  }
  const actual = await inBrowser(browser, publication, mode, journey, options);
  assert.deepEqual(actual, expected, name);
  const development = await inBrowser(browser, build(source, cli, true), mode, journey, options);
  assert.deepEqual(development, expected, name + ' development');
}

test('A1 an unread derive validates writes across routes', async () => {
  const code = base({state: '  state b = 2\n', derive: '  derive check = 1 / (x - b)\n',
    opening: count + '\n' + item, actions: '  action second\n    b = 1\n',
    detail: '        button press=second testId="second"\n          text b.toString() testId="b"'});
  await read(code, 'after division refusal', 'without-precommit', async ({page, open}) => {
    await open();
    await page.getByTestId('increment').click();
    await clickRoute(page, 'open', 'item');
    await page.getByTestId('second').click();
    return page.getByTestId('b').textContent();
  }, '2', {admitted: false});
});

test('A2 a reload validates against the retained visit', async () => {
  const code = base({state: '  state n = 1\n', derive: '  derive check = 1 / (top(nav).id > 1 ? n : 1)\n',
    opening: count + '\n' + item, actions: '  action zero\n    n = 0\n',
    detail: home + '\n        button press=zero testId="zero"\n          text n.toString() testId="n"'});
  await read(code, 'after visit refusal', 'precommit', async ({page, open}) => {
    await open();
    await clickRoute(page, 'open', 'item');
    await clickRoute(page, 'home', 'root');
    await clickRoute(page, 'open', 'item');
    await page.reload();
    await page.getByTestId('zero').click();
    return page.getByTestId('n').textContent();
  }, '1', {admitted: false});
});

test('A3 two writes publish and update together', async () => {
  const code = base({state: '  state y = 0\n', actions: '  action both\n    x = 1\n    y = 2\n',
    opening: '        text x.toString() testId="x"\n        text y.toString() testId="y"\n' +
      '        button press=both testId="both"\n          text "Both"\n' + item, forward: false});
  await read(code, 'two writes', 'precommit', async ({page, open}) => {
    await open();
    await page.getByTestId('both').click();
    return [await page.getByTestId('x').textContent(), await page.getByTestId('y').textContent()];
  }, ['1', '2'], {admitted: false});
});

test('A4 cold routing refuses malformed context and canonicalizes an unused query', async () => {
  const code = base({opening: count + '\n' + item});
  await read(code, 'cold address', 'precommit', async ({page, open, errors}) => {
    await open('/?_context', {waitDoor: false});
    const refusal = JSON.parse(await page.locator('body').innerText());
    const active = await page.getByTestId('increment').count();
    await open('/?tracking=x#part');
    const url = new URL(page.url());
    return {refusal, active, search: url.search, hash: url.hash, errors};
  }, {
    refusal: {reason: 'Syntax', detail: '_context', fix: 'write each query parameter as name=value'},
    active: 0, search: '', hash: '#part', errors: [],
  }, {admitted: true});
});

test('A5 Forward keeps a private draft only in its live document', async () => {
  const code = base({state: '  state title = "Read only"\n  state draft = ""\n',
    actions: '  action edit(value: string)\n    draft = value\n',
    opening: '        text title\n' + item,
    detail: '        input value=draft input=edit autocomplete="off" aria-label="Draft" testId="draft"\n        text draft testId="echo"'});
  await read(code, 'after Forward', 'precommit', async ({page, open}) => {
    await open();
    await clickRoute(page, 'open', 'item');
    await page.getByTestId('draft').fill('Retained');
    assert.equal(await page.getByTestId('echo').textContent(), 'Retained');
    await page.evaluate(() => { self.draftDocument = true; });
    await page.goBack();
    await page.getByTestId('root').waitFor();
    await page.goForward();
    await page.getByTestId('echo').waitFor({state: 'attached'});
    const live = await page.evaluate(() => Boolean(self.draftDocument));
    assert.equal(await page.getByTestId('echo').textContent(), live ? 'Retained' : '');
    return page.evaluate(() => JSON.stringify(navigation.entries().map(e => e.getState())).includes('Retained'));
  }, false, {admitted: true});
});

test('A6 a second template named __proto__ paints', async () => {
  const code = base({opening: count + '\n' + item, third: '__proto__'});
  await read(code, 'third route', 'precommit', async ({page, open}) => {
    await open();
    await clickRoute(page, 'open', 'item');
    await clickRoute(page, 'third', 'third-page');
    return page.getByTestId('third-page').textContent();
  }, 'Third page', {admitted: true});
});

test('A7 a deferred view retains its coarse-pointer width', async () => {
  const code = 'type Window = { pointer: string }\n' + base({opening: count + '\n' + item, viewport: '  resource viewport = exactViewport() as shape Window\n',
    detail: '        box width=(viewport.pointer == "coarse" ? "80px" : "30px") height=20 testId="width"'});
  await read(code, 'computed pointer width', 'precommit', async ({page, open}) => {
    await open();
    assert.equal(await page.evaluate(() => matchMedia('(pointer: coarse)').matches), true);
    await clickRoute(page, 'open', 'item');
    return page.getByTestId('width').evaluate(el => getComputedStyle(el).width);
  }, '80px', {coarse: true, admitted: false});
});

test('A8 the navigation handler applies its scheme command without precommit', async () => {
  const code = base({opening: count + '\n' + item, effect: '    setScheme("dark")\n'});
  await read(code, 'applied scheme', 'without-precommit', async ({page, open}) => {
    await open();
    await clickRoute(page, 'open', 'item');
    return page.locator('html').evaluate(el => getComputedStyle(el).colorScheme);
  }, 'dark', {admitted: false});
});

test('A9 a literal link opens under a policy that blocks eval', async () => {
  const code = base({opening: count + '\n' + item});
  await read(code, 'policy link', 'precommit', async ({page, open, errors}) => {
    await open();
    await clickRoute(page, 'open', 'item');
    return errors;
  }, [], {csp: true, admitted: true});
  const publication = build(code, cli);
  await inBrowser(browser, publication, 'without-precommit', async ({page, open, transfers, documents}) => {
    await open();
    assert.equal(await page.evaluate(() => typeof NavigationPrecommitController), 'undefined');
    await clickRoute(page, 'open', 'item');
    assert.deepEqual(documents, ['/'], 'a policy that blocks eval opens the link in the same document');
    const {press, continuation, templates} = publication.regions;
    assert.deepEqual([...new Set(transfers)].sort(), [press, continuation, templates.home, templates.item].sort(),
      'the link and its press loader import only the selected modules');
  }, {csp: true});
});

test('B an authored route can occupy the destination template pathname', () => {
  const initial = build(base(), cli);
  assert.equal(initial.ok, true);
  assert.ok(initial.regions, 'the source without a collision uses templates');
  const path = initial.regions.templates.item;
  const code = base({path});
  if (control) assert.equal(build(code, control).ok, true);
  const result = build(code, cli);
  assert.equal(result.ok, true, JSON.stringify(result.findings));
  assert.equal(result.regions, undefined);
  assert.ok(readFileSync(join(result.out, path.slice(1), 'index.html')).length);
});

test('C a flattened template omits empty view functions', () => {
  const site = build(flattenedSource(), cli);
  assert.equal(site.ok, true);
  assert.ok(site.regions, 'the flattened fixture uses templates');
  const template = readFileSync(join(site.out, site.regions.templates.item), 'utf8');
  assert.doesNotMatch(template, /function j\d+\([^)]*\)\{return \[\]\}/);
});

const request = readFileSync(join(import.meta.dir, 'app.contract'), 'utf8');
test('D the request door keeps the existing behavior in both fallback modes', async () => {
  const journey = async ({page, open, documents}) => {
    await open();
    await page.getByTestId('increment').click();
    await page.getByTestId('open').click({noWaitAfter: true});
    const item = await page.getByTestId('item').waitFor().then(() => true, () => false);
    return {documents, item, counter: await page.getByTestId('count').allTextContents()};
  };
  const expected = {documents: ['/', '/items/one'], item: true, counter: ['0']};
  const lane = build(request, cli);
  assert.deepEqual(await inBrowser(browser, lane, 'without-navigation', journey), expected);
  if (control) {
    const main = build(request, control);
    assert.deepEqual(await inBrowser(browser, main, 'without-navigation', journey), expected);
    const reference = await inBrowser(browser, main, 'without-precommit', journey);
    assert.deepEqual(await inBrowser(browser, lane, 'without-precommit', journey), reference);
  }
}, 15000);

test.skipIf(!control)('E changing a static destination script fails the corpus comparison', () => {
  const source = base({opening: count + '\n' + item});
  const reference = build(source, control);
  const candidate = build(source, cli);
  assert.ok(reference.ok && candidate.ok && candidate.regions);
  const path = join(candidate.out, 'b/index.html');
  const doc = readFileSync(path, 'utf8');
  const report = byteReport();
  compareLiteralPublication(report, 'candidate', reference.out, candidate.out, candidate.regions);
  assert.deepEqual(report.failures, []);
  assert.equal(doc.split('</body>').length, 2);
  writeFileSync(path, doc.replace('</body>', '<script>throw Error("unexpected script")</script></body>'));
  compareLiteralPublication(report, 'seeded', reference.out, candidate.out, candidate.regions);
  assert.deepEqual(report.failures, [['seeded', 'b/index.html', 'unselected document differs']]);
});

test('E a missing view function is detected when a destination control reveals its arm', async () => {
  const opening = '        text "Item" testId="item"';
  const flattened = flattenedSource();
  assert.equal(flattened.split(opening).length, 2);
  const code = flattened.replace(opening, opening + `
        if label == "Changed"
          text "Conditional details" testId="conditional"`);
  const candidate = build(code, cli);
  assert.ok(candidate.ok && candidate.regions);
  const confirmed = async ({page, open}) => {
    await open();
    await clickRoute(page, 'open', 'item');
    assert.equal(await page.getByTestId('conditional').count(), 0);
    await page.getByTestId('first').click();
    return {text: await page.getByTestId('conditional').allTextContents(),
      failure: await page.evaluate(() => globalThis.templateFailure ?? null)};
  };
  const expected = {text: ['Conditional details'], failure: null};
  for (const publication of [control ? build(code, control) : build(code, cli, true), candidate]) {
    assert.deepEqual(await inBrowser(browser, publication, 'precommit', confirmed), expected);
  }
  const path = join(candidate.out, candidate.regions.templates.item);
  const template = readFileSync(path, 'utf8');
  const declarations = [...template.matchAll(/function (j\d+)\([^)]*\)\{[^}]*'data-testid':"conditional"/g)];
  assert.equal(declarations.length, 1, 'the conditional arm has one text definition');
  const name = declarations[0][1];
  const anchor = `function ${name}(`;
  assert.equal(template.split(anchor).length, 2, 'remove only the conditional definition');
  const seeded = template.replace(anchor, 'function removed(');
  writeChunk(candidate.out, candidate.regions.templates.item, wrapChunk(seeded, `return ()=>{
    try{return view()}catch(error){globalThis.templateFailure=error.message;throw error;}
  };`));
  const observation = await inBrowser(browser, candidate, 'precommit', confirmed);
  assert.deepEqual(observation, {text: [], failure: name + ' is not defined'});
  assert.throws(() => assert.deepEqual(observation, expected), {code: 'ERR_ASSERTION'});
});

test('cold address validation bounds route row reads before a refusal', async () => {
  const readings = [];
  for (const count of [8, 64]) {
    const anchor = '    item "/b" render=build';
    const source = literalSource({nested: true});
    assert.equal(source.split(anchor).length, 2);
    const extras = Array.from({length: count - 2}, (_, i) => `    extra${i} "/extra/${i}" render=build`);
    const site = build(source.replace(anchor, [anchor, ...extras].join('\n')), cli);
    assert.ok(site.ok && site.regions);
    const query = '/?_context=/extra/' + (count - 3);
    const file = join(site.out, 'index.html');
    const html = readFileSync(file, 'utf8');
    const parser = 'function routeURL(raw,external=false){';
    assert.equal(html.split(parser).length, 2);
    const observe = async mode => inBrowser(browser, site, mode, async ({page, open}) => {
      const start = performance.now();
      await open(query, {waitDoor: false});
      const refusal = JSON.parse(await page.locator('body').innerText());
      assert.equal(refusal.reason, 'Placement');
      assert.equal(refusal.detail, 'extra' + (count - 3));
      return {rows: await page.evaluate(() => globalThis.openRows), ms: performance.now() - start};
    });
    assert.equal((await observe('precommit')).rows, undefined, 'the release has no counter');
    const track = `globalThis.openRows=0;
      const counted=predicate=>Array.prototype.find.call(routeRows,row=>(++globalThis.openRows,predicate(row)));`;
    // The root matches the first row. Its context matches the last row.
    const bound = ({rows}) => assert.ok(rows <= count + 1, 'cold address exceeds the route row bound');
    for (const mode of ['precommit', 'without-precommit']) {
      writeFileSync(file, html.replace(parser, track + 'routeRows.find=counted;' + parser));
      const normal = await observe(mode);
      bound(normal);
      assert.equal(normal.rows, count + 1);
      writeFileSync(file, html.replace(parser, track + 'routeRows.find=f=>(counted(()=>false),counted(f));' + parser));
      const seeded = await observe(mode);
      assert.equal(seeded.rows, 3 * count + 1);
      assert.throws(() => bound(seeded), /exceeds the route row bound/);
      readings.push({count, mode, ...normal, seededRows: seeded.rows});
    }
    // Nothing evaluates text: a journey makes no evaluation attempt, and one seeded call is counted.
    const probes = async (mode, seed = '') => {
      writeFileSync(file, html.replace(parser, seed + parser));
      return inBrowser(browser, site, mode, async ({page, open}) => {
      await open();
      assert.equal(await page.getByTestId('count').textContent(), '0');
      const idle = await page.evaluate(() => globalThis.evalAttempts);
      await clickRoute(page, 'open', 'item');
      await clickRoute(page, 'home', 'count');
      return {idle, total: await page.evaluate(() => globalThis.evalAttempts)};
      }, {init: () => {
        globalThis.evalAttempts = 0;
        const native = globalThis.eval;
        // The driver's own evaluate calls arrive through the page's eval; only the page's count.
        globalThis.eval = code => {
          if (!new Error().stack.includes('UtilityScript')) globalThis.evalAttempts++;
          return native(code);
        };
      }});
    };
    const probeBound = ({idle, total}) => {
      assert.equal(idle, 0, 'the idle document makes no evaluation attempt');
      assert.equal(total, 0, 'the document makes no evaluation attempt');
    };
    const allowed = await probes('precommit');
    probeBound(allowed);
    const unavailable = await probes('without-precommit');
    probeBound(unavailable);
    const repeated = await probes('precommit', "eval('0');");
    assert.deepEqual(repeated, {idle: 1, total: 1});
    assert.throws(() => probeBound(repeated), /makes no evaluation attempt/);
    readings.push({count, evalAttempts: allowed, withoutPrecommit: unavailable, repeated});
  }
  console.info('Cold address work', JSON.stringify(readings));
}, 30000);

test('a tab-list marker keeps the full publication', () => {
  const source = literalSource({nested: true});
  const anchor = '      text "End" height=1800';
  assert.equal(source.split(anchor).length, 2);
  const code = source.replace(anchor, '      column role="tablist"\n  ' + anchor);
  const result = build(code, cli);
  assert.equal(result.ok, true, JSON.stringify(result.findings));
  assert.equal(result.regions, undefined, 'the plan does not admit an optional tab carrier');
  if (control) {
    const reference = build(code, control);
    assert.equal(reference.ok, true);
    assertControlPublication('tab-list', reference.out, result.out);
    const entry = join(result.out, 'index.html');
    writeFileSync(entry, readFileSync(entry, 'utf8') + ' ');
    assert.throws(() => assertControlPublication('tab-list', reference.out, result.out),
      /tab-list control publication/);
  }
});
