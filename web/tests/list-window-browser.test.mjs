import { afterAll, beforeAll, expect, test } from 'bun:test';
import { createHash } from 'node:crypto';
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { tool } from '../../tools/browser/paths.mjs';
import { once, rejectionMessage } from './support/differential.mjs';
import { fragmentLanding, fragmentCost } from './support/list-window-fragments.mjs';
import { registerFirstMeasuredPaint } from './support/list-window-paint.mjs';
import { measuredSelections, measuredSource, registerMeasuredCases } from './support/list-window-measured.mjs';
import { keptHeightSelections, keptHeightSource, registerKeptHeights } from './support/list-window-kept-heights.mjs';
import { capturePorts, captureSource } from './support/list-window-capture-fixtures.mjs';
import { registerCaptureCases } from './support/list-window-capture.mjs';
import { journeys, journeySource, registerCaptureJourneys } from './support/list-window-capture-journeys.mjs';
import { routeReadings, routeReadingSource, registerRouteReadings } from './support/list-window-route-readings.mjs';
import { registerMountedControls } from './support/list-window-controls.mjs';
import { brotliCompressSync, constants } from 'node:zlib';
const root = resolve(import.meta.dir, '../..');
const engine = process.env.EXACT_WINDOW_BROWSER ?? 'chromium';
const captureOnly = process.env.EXACT_WINDOW_CAPTURE_ONLY === '1';
const fixture = join(root, 'apps/web-fixture/list-window');
const cli = process.env.EXACT_LIST_WINDOW_CLI ?? tool(root, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
const sizes = [24, 84, 840];
const pitch = 96;
const height = 480;
const replyUrl = 'https://window.example/page';
let work, browser, server;
const inputs = new Map(), documents = new Map();
const assets = new Map([['/window-fixture-font.ttf', Bun.file(join(root, 'web/tests/fixtures/InterVariable.ttf'))]]);

function published(key) {
  if (documents.has(key) || !inputs.has(key)) return documents.get(key);
  const { app, mode, selection } = inputs.get(key);
  const out = join(work, key);
  const args = [cli, '--static-web', 'build', app, '--out', out, '--json'];
  if (mode === 'development') args.push('--dev');
  const result = Bun.spawnSync(args, { cwd: root });
  expect(result.exitCode, key + ' ' + result.stdout.toString() + result.stderr.toString()).toBe(0);
  const html = route => readFileSync(join(out, route, 'index.html'), 'utf8');
  const pages = [html(''), selection === '-fragment-cold-baked' ? '' : html('detail')];
  if (['-capture-shared', '-shared-heights'].includes(selection)) pages.push(html('again'));
  for (const file of new Bun.Glob('regions/*.js').scanSync(out)) assets.set('/' + file, Bun.file(join(out, file)));
  documents.set(key, pages);
  return pages;
}

beforeAll(async () => {
  work = mkdtempSync(join(tmpdir(), 'list-window-'));
  const source = readFileSync(join(fixture, 'app.contract'), 'utf8');
  for (const selection of ['', '-platform', '-network', '-baked', '-tabs', '-estimate', '-variable', '-variable-baked', '-plain-rows', '-row-input', '-unsupported', '-anchor', '-constrained', '-zero', '-tall', '-tall-baked', '-shape-baked', '-new-shape-baked', '-fragment-baked', '-fragment-cold-baked', '-no-ids', '-visibility-events', ...measuredSelections, ...keptHeightSelections, ...capturePorts.keys(), ...journeys.keys(), ...routeReadings.keys()]) for (const port of ['document', 'element']) {
    if (captureOnly && !journeys.has(selection) && !routeReadings.has(selection) && selection !== '-kept-write-sequence') continue;
    if (routeReadings.has(selection) && routeReadings.get(selection) !== port) continue;
    const tabs = selection === '-tabs' || selection === '-kept-tab';
    if (tabs && port === 'document') continue;
    if (journeys.has(selection) && !journeys.get(selection).includes(port)) continue;
    if (capturePorts.has(selection) && !capturePorts.get(selection).includes(port)) continue;
    if (selection === '-constrained' && port === 'element') continue;
    const app = join(work, port + selection);
    mkdirSync(app);
    writeFileSync(join(app, 'app.json'), readFileSync(join(fixture, 'app.json')));
    let authored = port === 'document' ? source :
      once(source, 'max-height="none"', 'height=480 overflow-y="auto"');
    if (selection === '-platform') {
      authored = once(authored, 'component App:\n', 'type Port = { width: number }\ncomponent App:\n  resource port = exactViewport() as shape Port\n');
      authored = once(authored, 'text `${edges}` testId="edges"', 'text `${edges}` testId="edges"\n            text `${port.width}` display="none" testId="observed"');
    }
    if (selection === '-network' || tabs) {
      authored = once(authored, 'component App:\n', [
        'type Page = { rows: number }', 'source nextPage() -> Page:', '  url "' + replyUrl + '"',
        'component App:', '  state requested = false',
        '  resource answer = nextPage() when requested as shape Page else empty()',
        '  action request:', '    requested = true', '  action cancel:', '    requested = false', '',
      ].join('\n'));
      authored = once(authored, 'range(count + prepended)', 'range(count + prepended + answer.rows)');
      authored = once(authored, '            text `${edges}`', [
        '            button press=request testId="request":', '              text "Request"',
        '            button press=cancel testId="cancel":', '              text "Cancel"',
        '            text `${edges}`',
      ].join('\n'));
    }
    if (selection === '-no-ids') authored = once(authored, ' id=`row-${position - prepended}`', '');
    if (selection === '-constrained') authored = once(authored, '        column:\n', '        column height=480:\n');
    if (selection === '-zero' || selection.startsWith('-tall')) {
      const rowHeight = selection === '-zero' ? '(position < 10 ? 0 : 96)' : '(position == 0 ? 131 : 132)';
      authored = once(authored, 'row height=96 gap=8', `row height=${rowHeight} overflow="hidden" gap=8`);
      authored = once(authored, 'height=96 flex=1', 'height="100%" flex=1');
    }
    if (selection === '-tall-baked') authored = once(authored,'estimated-item-height=96','estimated-item-height=64');
    if (selection === '-tall') authored = once(authored,'reach-margin="0px"','reach-margin="12px 24px"');
    if (selection.endsWith('shape-baked')) {
      if (selection.startsWith('-new')) authored = once(authored,'state prepended = 0', 'state prepended = 12');
      authored = once(authored, '                for card in ', [
        '                if position - prepended < 0:',
        '                  link href="/detail" testId="different-shape":',
        '                    text "Different child"',
        '                for card in ',
      ].join('\n'));
    }
    if (selection.startsWith('-fragment-')) {
      authored = once(authored, '          row height=40:', [
        '          row height=40:',
        '            link href="#row-769" testId="far-fragment":',
        '              text "Far row"',
      ].join('\n'));
    }
    if (selection === '-fragment-baked' && port === 'document') {
      authored = once(authored, ' id=`row-${position - prepended}`', '');
      authored = once(authored, '                for card in ', '                if position >= 0:\n                  text "Anchor" id=`row-${position - prepended}`\n                for card in ');
    }
    if (selection === '-anchor') {
      authored = once(authored, 'row height=96 gap=8', 'row height=(position == 839 ? 97 : 96) gap=8');
      authored = once(authored, 'height=96 flex=1', 'height="100%" flex=1');
      authored = once(authored, '          row height=40:', '          row height=40:\n            button press=fill(0) testId="fill-0":\n              text "Empty"');
    }
    if (selection === '-estimate') authored = once(authored,'estimated-item-height=96','estimated-item-height=64');
    if (selection === '-variable') {
      authored = once(authored,'component App:\n',
        'type WindowMetrics = { width: number }\ncomponent App:\n  resource metrics = exactViewport() as shape WindowMetrics\n  state growRow = false\n  action changeHeight:\n    growRow = !growRow\n');
      authored = once(authored,'            text `${edges}`',
        '            button press=changeHeight testId="change-height":\n              text "Change height"\n            text `${edges}`');
      authored = once(authored, 'row height=96 gap=8',
        'row height=(position == 0 && metrics.width < 400 ? 96 : (growRow && position == 6 ? 108 : (position % 3 == 0 ? 72 : (position % 3 == 1 ? 96 : 120)))) gap=8');
      authored = once(authored, 'height=96 flex=1', 'height="100%" flex=1');
    }
    if (selection === '-variable-baked') {
      authored = once(authored,'row height=96 gap=8',
        'row height=(position % 3 == 0 ? 72 : (position % 3 == 1 ? 96 : 120)) gap=8');
      authored = once(authored, 'height=96 flex=1', 'height="100%" flex=1');
    }
    if (selection === '-plain-rows') {
      authored = once(authored, ' reachend=reached reach-margin="0px"', '');
      const children = source.slice(source.indexOf('                for card in '));
      authored = once(authored, children, '');
    }
    if (selection === '-row-input') {
      authored = once(authored,'  state picked = -1\n',
        '  state picked = -1\n  state note = ""\n  action typeNote(value: string)\n    note = value\n');
      authored = once(authored,'                link href="/detail"',
        '                input value=note input=typeNote aria-label="Row note" testId=`note-${position - prepended}`\n                link href="/detail"');
    }
    if (selection === '-unsupported') authored = once(authored,'row height=96 gap=8','row height=96 max-height=120 gap=8');
    if (selection.endsWith('-baked')) authored = once(authored, 'state count = 0',
      'state count = ' + (selection.startsWith('-fragment-') ? 840 : 84));
    if (tabs) {
      authored = once(authored, '  list "/"\n  detail "/detail"', '  tab list "/"\n    detail "/detail"\n  tab other "/other"');
      const start = '      if top(nav).name == "detail"';
      const at = authored.indexOf(start);
      if (at < 0 || at !== authored.lastIndexOf(start)) throw Error('expected one fixture route body');
      const branch = authored.slice(at).replace('top(nav).name', 'visit.name')
        .replace('      else:\n', '      elif visit.name == "list":\n')
        .replace('height=96 flex=1 testId=', 'height=96 flex=1 overflow="hidden" testId=');
      authored = authored.slice(0, at) + [
        '      for tab in nav.tabs key=tab.name:',
        '        for visit in tab.stack key=visit.id:',
        '          column navigationKey=`${visit.id}`:',
        ...branch.trimEnd().split('\n').map(line => '      ' + line), '',
      ].join('\n');
      authored = once(authored, '                      link href="/detail"', [
        '                      scroll height=44 width=90 overflow-x="auto" testId=`strip-${position - prepended}`:',
        '                        view width=360 height=16',
        '                      link href="/detail"',
      ].join('\n'));
    }
    if(selection==='-fragment-cold-baked'){
      const start=authored.indexOf('component App');
      const action=authored.indexOf('  action follow(');
      const body=authored.indexOf('        column:\n');
      if(start<0||action<start||body<action)throw Error('missing cold list fixture section');
      authored=authored.slice(start,action)+'  view:\n    main:\n'+
        authored.slice(body).split('\n').map(line=>line.slice(2)).join('\n');
      authored=once(authored,'href="/detail"','href="#row-0"');
    }
    authored = keptHeightSource(measuredSource(authored, selection, port), selection);
    authored = journeySource(captureSource(authored, selection), selection, port);
    if (selection === '-visibility-events') {
      const shared = readFileSync(join(root, 'web/tests/fixtures/window-visibility.contract'), 'utf8');
      authored = port === 'element' ? shared : once(shared, 'height=480 overflow-y="auto"', 'max-height="none"');
    }
    writeFileSync(join(app, 'app.contract'), routeReadingSource(authored, selection));
    for (const mode of ['release', 'development'])
      inputs.set(port + '-' + mode + selection, { app, mode, selection });
  }
  browser = await suiteBrowser(engine);
  server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
    const { pathname, searchParams } = new URL(req.url);
    if (assets.has(pathname)) return new Response(assets.get(pathname));
    const fixture = searchParams.get('case') ?? req.headers.get('cookie')?.match(/(?:^|; )fixture=([^;]+)/)?.[1];
    const html = published(fixture)?.[pathname === '/again' ? 2 : Number(pathname === '/detail')];
    return new Response(html, { headers: { 'content-type': 'text/html' } });
  } });
}, 120000);

afterAll(async () => {
  await browser?.close();
  server?.stop(true);
  if (work) rmSync(work, { recursive: true, force: true });
});

const frames = page => page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(resolve)))));
const fill = (page, size) => page.evaluate(size => document.querySelector('[data-testid=fill-' + size + ']').click(), size);
const mounted = page => page.evaluate(() => Array.from(document.querySelectorAll('[data-testid^=row-]'), el => Number(el.dataset.testid.slice(4))));
const scroll = (page, port, offset) => page.evaluate(([port, offset]) => {
  if (port === 'document') window.scrollTo(0, offset + 40);
  else document.querySelector('[data-testid=list]').scrollTop = offset;
}, [port, offset]);

test('a uniform measured element window observes its port and rows together', () =>
  withPage('element','release',async page => {
    await fill(page,24);
    await frames(page);
    const shared = await page.getByTestId('list').evaluate(list => window.resizeTargets
      .filter(targets => targets.includes(list) || targets.includes(list.firstElementChild))
      .map(targets => targets[0] === list && targets.length > 1 && targets.slice(1).every(node => node.parentElement === list.firstElementChild)));
    expect(shared, 'one observer owns port and mounted rows').toEqual([true]);
  },'-variable',() => {
    const Native = ResizeObserver, log = window.resizeTargets = [];
    window.ResizeObserver = class extends Native {
      constructor(callback) { super(callback); this.targets = []; log.push(this.targets); }
      observe(node, options) { this.targets.push(node); super.observe(node, options); }
    };
  }));
function changeDocument(key, name, change) {
  const [home, ...pages] = published(key);
  documents.set(key + name, [change(home), ...pages]);
}
async function withPage(port, mode, run, suffix = '', setup, hash = '', deviceScaleFactor = 1) {
  if (!browser.browser.isConnected()) browser = await suiteBrowser(engine);
  const page = await browser.newPage({ viewport: { width: 420, height }, deviceScaleFactor });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  try {
    if (setup) for (const script of [setup].flat()) await page.addInitScript(script);
    if (suffix.endsWith('-baked')) await page.addInitScript(() => {
      const observer = new MutationObserver(() => {
        const row = document.querySelector('[data-testid=row-0]');
        if (row) {
          window.bakedRow = row;
          observer.disconnect();
        }
      });
      observer.observe(document,{childList:true,subtree:true});
    });
    const fixture = port + '-' + mode + suffix;
    await page.context().addCookies([{name:'fixture', value:fixture, url:server.url.href}]);
    await page.goto(server.url.href + hash);
    await frames(page);
    expect(errors).toEqual([]);
    await run(page);
    expect(errors).toEqual([]);
  } finally {
    await page.context().close();
  }
}
test('the empty proven release document holds its Brotli ceiling', () => {
  const [html] = published('document-release');
  const guard = 'if(row.children&&row.windowPitch===undefined)adopt';
  expect(html).not.toContain(guard);
  expect(published('document-release-baked')[0]).toContain(guard);
  const byteCeiling = doc => {
    const bytes = brotliCompressSync(doc,{params:{
      [constants.BROTLI_PARAM_QUALITY]:11, [constants.BROTLI_PARAM_LGWIN]:22,
    }}).length;
    // The control publication of the same empty fixture was 11,339 bytes.
    expect(bytes,'empty proven publication bytes').toBeLessThanOrEqual(11339 + 1100);
  };
  byteCeiling(html);
  const excess = Array.from({length:128},(_,i)=>
    createHash('sha256').update('window byte seed ' + i).digest('base64')).join('');
  expect(() => byteCeiling(html+'<!--'+excess+'-->')).toThrow('empty proven publication bytes');
});

async function counts(page, port, mode) {
  expect(await page.locator('[data-testid=literal]').textContent()).toBe('/*control.window-children*/');
  const samples = [];
  for (const size of sizes) {
    await fill(page, size);
    await scroll(page, port, 0);
    await page.waitForFunction(size => document.querySelector('[aria-posinset="1"]')
      ?.getAttribute('aria-setsize') === String(size), size, { timeout: 12000 });
    const rows = await mounted(page);
    expect(rows, 'mount bound for ' + size + ' rows').toEqual([0, 1, 2, 3, 4, 5, 6]);
    const watch = () => page.evaluate(() => {
      const list = document.querySelector('[data-testid=list]');
      const added = new Set(), removed = new Set();
      const observe = new MutationObserver(records => {
        for (const change of records) for (const [nodes, ids] of [
          [change.addedNodes, added], [change.removedNodes, removed],
        ]) for (const node of nodes) {
          if (node.nodeType !== 1) continue;
          const row = node.matches('[data-testid^=row-]') ? node : node.querySelector('[data-testid^=row-]');
          if (row) ids.add(row.dataset.testid);
        }
      });
      observe.observe(list, { childList: true, subtree: true });
      window.rowChanges = () => { observe.disconnect(); return { added:[...added], removed:[...removed] }; };
    });
    const work = () => page.evaluate(() => document.querySelector('[data-testid=list]').windowRowWork ?? null);
    await watch();
    const before = await work();
    const time = performance.now();
    await scroll(page, port, pitch * 2);
    await frames(page);
    const edits = await page.evaluate(() => window.rowChanges());
    expect(edits.added.sort()).toEqual(['row-7', 'row-8']);
    expect(edits.removed).toEqual(['row-0']);
    expect(await mounted(page)).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
    const after = await work();
    const positions = after && after.positions - before.positions;
    if (mode === 'development') {
      expect(positions, 'scroll work in row positions at ' + size).toBe(3);
      expect(after.mounted - before.mounted).toBe(2);
      expect(after.removed - before.removed).toBe(1);
      expect(after.reads - before.reads).toBeLessThanOrEqual(4);
    } else expect(after).toBeNull();
    await scroll(page, port, pitch * 2 + 2);
    await frames(page);
    await watch();
    const quiet = await work();
    await scroll(page, port, pitch * 2 + 3);
    await frames(page);
    expect(await page.evaluate(() => window.rowChanges()), 'quiet scroll membership').toEqual({added:[],removed:[]});
    const done = await work();
    if (mode === 'development') expect(done.positions - quiet.positions).toBe(0);
    samples.push({ rows: size, mounted: rows.length, added: edits.added.length, removed: edits.removed.length, positions, geometryReads:after && after.reads - before.reads, elapsedMs: performance.now() - time });
  }
  console.log(JSON.stringify({ port, mode, samples }));
}

for (const selection of ['', '-platform','-plain-rows']) for (const port of ['document', 'element']) for (const mode of ['release', 'development']) {
  test(port + ' ' + mode + selection + ' mounts one band and edits its edges', () => withPage(port, mode, async page => {
    if (selection === '-platform') expect(await page.locator('[data-testid=observed]').textContent()).toBe('420');
    await counts(page, port, mode);
  }, selection));
}

for (const mode of ['release', 'development']) test(mode + ' edits an input mounted inside a window', () =>
  withPage('element', mode, async page => {
    await fill(page,84);
    const input = page.getByTestId('note-0');
    await input.fill('Saved');
    await scroll(page,'element',pitch*15);
    await frames(page);
    await input.blur();
    await frames(page);
    await scroll(page,'element',0);
    await input.waitFor();
    expect(await input.inputValue()).toBe('Saved');
  },'-row-input'));
for (const mode of ['release','development']) {
  test(mode + ' uses proven height with a different authored estimate', () =>
    withPage('element',mode,page => counts(page,'element',mode),'-estimate'));
  test(mode + ' keeps containment for an unproved row root', () => withPage('element',mode,async page => {
    await fill(page,84);
    await frames(page);
    expect((await mounted(page)).length).toBe(84);
    expect(await page.locator('[data-testid=row-0]').evaluate(row => row.style.contentVisibility)).toBe('auto');
  },'-unsupported'));
}
function seed(port, mode, name, pivot, substitute, source = '') {
  const key = port + '-' + mode;
  const [home, detail] = published(key + source);
  documents.set(key + '-' + name, [once(home, pivot, substitute), detail]);
}
const measuredSeed = (...args) => seed(...args, '-variable');
test('a full-band seed fails the mounted-row acceptance after publication', async () => {
  const port = 'document', mode = 'release';
  seed(port, mode, 'full', /const end=Math\.min\(rows\.length,Math\.max\(first,[^;]+;/, 'const end=rows.length;');
  expect(await rejectionMessage(withPage(port, mode, page => counts(page, port, mode), '-full'))).toMatch('mount bound for 24 rows');
});

test('an excess retained-row walk fails the counted scroll acceptance', async () => {
  const port = 'element', mode = 'development';
  const line = 'windowWork.frames++;';
  seed(port, mode, 'excess', line, line + 'for(const row of rows)windowWork.positions++;');
  expect(await rejectionMessage(withPage(port, mode, page => counts(page, port, mode), '-excess'))).toMatch('scroll work in row positions at 24');
});
registerFirstMeasuredPaint(withPage, seed, engine);
registerMeasuredCases({ withPage, seed, frames, changeDocument, engine, replyUrl });
registerMountedControls({ cli, engine });
async function layoutsDuringCrossing(page, port) {
  const cdp = await page.context().newCDPSession(page);
  const framesAndLayouts = [];
  cdp.on('Tracing.dataCollected', ({value}) => {
    framesAndLayouts.push(...value.filter(event => event.name === 'Layout' || event.name === 'FireAnimationFrame' ||
      (event.name === 'EventDispatch' && event.args.data.type === 'scroll')));
  });
  await cdp.send('Tracing.start',{categories:'devtools.timeline',transferMode:'ReportEvents'});
  try {
    await scroll(page, port, pitch * 2);
    await frames(page);
  } finally {
    const ended = new Promise(resolve => cdp.once('Tracing.tracingComplete',resolve));
    await cdp.send('Tracing.end');
    await ended;
    await cdp.detach();
  }
  const callbacks = framesAndLayouts.filter(event => event.name !== 'Layout' && event.dur);
  expect(callbacks.some(event => event.name === 'FireAnimationFrame'), 'capture real animation callbacks').toBe(true);
  expect(callbacks.some(event => event.name === 'EventDispatch'), 'capture the scroll callback').toBe(true);
  return framesAndLayouts.filter(event => event.name === 'Layout' && callbacks.some(frame =>
    event.pid === frame.pid && event.tid === frame.tid && event.ts >= frame.ts && event.ts < frame.ts + frame.dur
  )).length;
}

async function checkCrossingLayout(page, port) {
  expect(await layoutsDuringCrossing(page,port), 'no forced layout during a crossing').toBe(0);
}

if (engine === 'chromium') {
  for (const mode of ['release','development']) for (const port of ['document','element']) {
    test.serial(port + ' ' + mode + ' reads before writing a crossing band', () => withPage(port, mode, async page => {
      for (const size of sizes) {
        await fill(page,size);
        await scroll(page,port,0);
        await frames(page);
        await checkCrossingLayout(page,port);
      }
    }));
  }
  test.serial('reading through a row write forces layout during a crossing', async () => {
    const anchor = 'rail.insertBefore(slot,next);';
    seed('element','release','forced-layout',anchor,anchor + 'void rail.offsetHeight;');
    expect(await rejectionMessage(withPage('element','release',async page => {
      await fill(page,84);
      await frames(page);
      await checkCrossingLayout(page,'element');
    },'-forced-layout'))).toMatch('no forced layout during a crossing');
  });
}

const click = (page, id) => page.evaluate(id => document.querySelector('[data-testid="' + id + '"]').click(), id);
const snapshot = (page, port, index) => page.evaluate(([port, index]) => {
  const list = document.querySelector('[data-testid=list]');
  const row = list.querySelector('[data-testid="row-' + index + '"]');
  const scroller = port === 'document' ? document.scrollingElement : list;
  return {
    extent: scroller.scrollHeight,
    offset: scroller.scrollTop,
    top: row?.getBoundingClientRect().top,
    focus: document.activeElement.dataset.testid ?? null,
  };
}, [port, index]);

async function journey(page, port) {
  await fill(page, 84);
  await scroll(page, port, pitch * 6 + 12);
  await frames(page);
  const before = await snapshot(page, port, 6);
  await click(page, 'append');
  await frames(page);
  const appended = await snapshot(page, port, 6);
  await click(page, 'refuse');
  await frames(page);
  expect(await snapshot(page, port, 6)).toEqual(appended);
  expect(await mounted(page)).toContain(6);
  expect(appended, 'append extent and anchor').toEqual({ ...before, extent: before.extent + 12 * pitch });
  expect(Math.abs(appended.top - (port === 'element' ? 28 : -12))).toBeLessThanOrEqual(1);

  await click(page, 'card-12');
  await page.evaluate(() => document.querySelector('[data-testid=card-12]').focus({preventScroll:true}));
  await scroll(page, port, pitch * 18);
  await frames(page);
  const away = await snapshot(page, port, 6);
  expect(away.focus, 'focus stays with the off-band row').toBe('card-12');
  expect(away.extent).toBe(appended.extent);
  expect((await mounted(page)).includes(6)).toBe(true);
  await page.evaluate(() => document.activeElement.blur());
  await frames(page);
  await page.locator('[data-testid=row-6]').waitFor({state:'detached'});
  await scroll(page, port, pitch * 6 + 12);
  await frames(page);
  expect(await page.locator('[data-testid=card-12]').textContent()).toBe('Selected');
  expect(await snapshot(page, port, 6)).toEqual(appended);
  await click(page, 'detail-6');
  await page.locator('[data-testid=detail]').waitFor();
  await page.goBack();
  await page.locator('[data-testid=list]').waitFor();
  await frames(page);
  expect(await snapshot(page, port, 6)).toEqual(appended);
  expect(await page.locator('[data-testid=card-12]').textContent()).toBe('Selected');
  await page.goForward();
  await page.locator('[data-testid=detail]').waitFor();
  await page.goBack();
  await page.locator('[data-testid=card-12]').waitFor();
  await frames(page);
  expect(await snapshot(page, port, 6), 'Back after Forward keeps the same row').toEqual(appended);
  await click(page, 'prepend');
  await frames(page);
  expect(await snapshot(page, port, 6), 'prepend preserves the row-relative anchor').toEqual({
    ...appended, extent:appended.extent + 12 * pitch, offset:appended.offset + 12 * pitch,
  });
}
for (const port of ['document', 'element']) for (const mode of ['release', 'development']) {
  test(port + ' ' + mode + ' keeps extent, focus, keyed value and Back anchor', () => withPage(port, mode, page => journey(page, port)));
}

test('a fixed rail height fails the append acceptance', async () => {
  const port = 'element', mode = 'release';
  const line = 'state.rail.style.height=(rows.length*pitch)+\'px\';';
  seed(port, mode, 'extent', line, 'state.rail.style.height=((state.initial ||= rows.length)*pitch)+\'px\';');
  expect(await rejectionMessage(withPage(port, mode, page => journey(page, port), '-extent'))).toMatch('append extent and anchor');
});

test('retiring the focused row fails the focus acceptance', async () => {
  const port = 'element', mode = 'release';
  const line = 'if(i>=0&&(i<first||i>=end)&&!pins.includes(i))pins.push(i);';
  seed(port, mode, 'focus', line, '');
  expect(await rejectionMessage(withPage(port, mode, page => journey(page, port), '-focus'))).toMatch('focus stays with the off-band row');
});

async function edges(page, port) {
  const reads = () => page.locator('[data-testid=edges]').textContent();
  expect(await reads()).toBe('0');
  await fill(page, 24);
  await frames(page);
  expect(await reads()).toBe('0');
  await scroll(page, port, 100000);
  await frames(page);
  expect(await reads()).toBe('1');
  await click(page, 'append');
  await frames(page);
  expect(await reads()).toBe('1');
  await scroll(page, port, 100000);
  await frames(page);
  expect(await reads()).toBe('2');
}

for (const port of ['document', 'element']) for (const mode of ['release', 'development']) {
  test(port + ' ' + mode + ' reaches the logical tail once per page', () => withPage(port, mode, page => edges(page, port)));
}

function holdRowMeasurements() {
  const Observer = window.ResizeObserver;
  const deliveries = [];
  let hold = true;
  window.ResizeObserver = class extends Observer {
    constructor(callback) {
      super((entries, observer) => {
        if (hold && entries.some(entry => entry.target.getAttribute('role') === 'listitem'))
          deliveries.push(() => callback(entries, observer));
        else callback(entries, observer);
      });
    }
  };
  window.releaseRowMeasurements = () => {
    hold = false;
    for (const deliver of deliveries.splice(0)) deliver();
  };
}

async function measuredEdge(page, port, size = 24) {
  await fill(page, size);
  const edges = () => page.locator('[data-testid=edges]').textContent();
  await scroll(page, port, 100000);
  await frames(page);
  expect(await mounted(page), 'only the estimated tail band is mounted').toContain(size - 1);
  expect((await mounted(page)).length, 'the estimated list is windowed').toBeLessThan(12);
  expect(await edges(), 'an unmeasured tail does not publish reachend').toBe('0');
  await page.evaluate(() => window.releaseRowMeasurements());
  await scroll(page, port, 100000);
  await frames(page);
  await page.waitForFunction(() => document.querySelector('[data-testid=edges]').textContent === '1');
}

for (const port of ['document', 'element']) for (const mode of ['release', 'development']) {
  test(port + ' ' + mode + ' waits for the measured tail', async () => {
    for (const size of sizes) await withPage(port, mode,
      page => measuredEdge(page, port, size), '-variable', holdRowMeasurements);
  });
}

for (const port of ['document', 'element']) for (const mode of ['release', 'development']) {
  test(port + ' ' + mode + ' adopts the naturally laid out measured first paint', async () => {
    const visible = page => page.getByTestId('list').evaluate((list,port) => {
      const top = port === 'document' ? 0 : list.getBoundingClientRect().top;
      return [...list.querySelectorAll('[data-testid^=row-]')].flatMap(node => {
        const bounds=node.getBoundingClientRect();
        return bounds.top < top + 480 && bounds.bottom > top ? [[node.dataset.testid,bounds.top,bounds.height]] : [];
      });
    },port);
    const staticPage = await browser.newPage({javaScriptEnabled:false, viewport:{width:420,height}});
    let firstPaint;
    try {
      await staticPage.goto(server.url + '?case=' + port + '-' + mode + '-variable-baked');
      firstPaint=await visible(staticPage);
      expect(firstPaint.length).toBeGreaterThanOrEqual(4);
    } finally { await staticPage.context().close(); }
    await withPage(port,mode,async page => {
      await frames(page);
      expect(await visible(page)).toEqual(firstPaint);
      expect(await page.evaluate(() => window.bakedRow === document.querySelector('[data-testid=row-0]'))).toBe(true);
    },'-variable-baked');
  });
}

test('an estimate used as edge geometry fails the measured paging acceptance', async () => {
  changeDocument('element-release-tall','-premature-edge',html=>once(once(html,
    'const b=w.measured?.(last)===false?0:', 'const b='),
    'w.slots.get(len-1)?.firstElementChild?.getBoundingClientRect()',
    '{top:w.offsetAt(len-1)-w.offset+topOfPort(),bottom:w.offsetAt(len)-w.offset+topOfPort()}'.replaceAll('topOfPort()', 'n.getBoundingClientRect().top+n.clientTop')));
  expect(await rejectionMessage(withPage('element','release',offPortTail,'-tall-premature-edge')))
    .toMatch('a displaced tail has no laid-out edge');
});

async function variableAnchor(page, port, mode, sizesToCheck = sizes, heldX = 120) {
  const rows = i => page.locator('[data-testid=row-' + i + ']');
  const total = () => page.locator('[data-testid=list]').evaluate(list => list.firstElementChild.offsetHeight);
  const position = () => snapshot(page, port, 7);
  const work = () => page.locator('[data-testid=list]').evaluate(list => list.windowRowWork ?? null);
  const samples = [];
  for (const size of sizesToCheck) {
    await fill(page, size);
    await scroll(page, port, 0);
    await frames(page);
    expect(await Promise.all([0,1,2].map(i => rows(i).evaluate(row => row.offsetHeight)))).toEqual([72,96,120]);
    await scroll(page, port, pitch * 7 + 12);
    await rows(7).waitFor();
    await frames(page);
    const before = await position();
    const baseline = await work();
    const started = performance.now();
    const positions = page.evaluate(port => new Promise(resolve => {
      const samples = [];
      const sample = () => {
        const node = document.querySelector('[data-testid=row-7]');
        const list = document.querySelector('[data-testid=list]');
        const origin = port === 'document' ? 0 : list.getBoundingClientRect().top;
        if (node) samples.push(node.getBoundingClientRect().top - origin);
        if (samples.length >= 8) resolve(samples);
        else requestAnimationFrame(sample);
      };
      requestAnimationFrame(sample);
    }), port);
    await click(page, 'change-height');
    const observed = await positions;
    expect(observed.filter(top => Math.abs(top - observed.at(-1)) > 1).length,
      'at most the first anchor frame differs from the settled one').toBeLessThanOrEqual(1);
    expect(Math.abs((await position()).top - before.top), 'the settled correction keeps its anchor').toBeLessThanOrEqual(1);
    expect((await mounted(page)).length).toBeLessThanOrEqual(Math.ceil(height / 72) + 4);
    const done = await work();
    if (mode === 'development') {
      expect(done.patches - baseline.patches, 'one accepted view and one measurement each patch at most a band').toBeLessThanOrEqual(2 * (Math.ceil(height / 72) + 4));
      const steps = 1 + Math.ceil(Math.log2(size + 1));
      const allowance = steps * (12 * (done.frames - baseline.frames)
        + done.positions - baseline.positions + done.measurements - baseline.measurements);
      expect(done.prefix - baseline.prefix, 'prefix work follows observed rows and band visits').toBeLessThanOrEqual(allowance);
      expect(done.reindexed - baseline.reindexed, 'one height edit leaves row identity positions alone').toBe(0);
    } else expect(done).toBeNull();
    samples.push({size, elapsedMs:performance.now() - started, frames:observed.length,
      position:before.top, patches:done && done.patches - baseline.patches,
      prefix:done && done.prefix - baseline.prefix, measured:done && done.measurements - baseline.measurements});

    const expanded = await total();
    await page.mouse.move(heldX, 200);
    await page.mouse.down();
    await click(page, 'change-height');
    await frames(page);
    expect(await total(), 'the rail keeps its height while pressed').toBeGreaterThanOrEqual(expanded);
    await page.mouse.move(1, 1);
    await page.mouse.up();
    try {
      await page.waitForFunction(extent => document.querySelector('[data-testid=list]')?.firstElementChild.offsetHeight === extent - 36, expanded, {timeout:2000});
    } catch (error) {
      if(error.name!=='TimeoutError')throw error;
      expect(await total(), 'the rail settles after pointer release').toBe(expanded - 36);
    }
  }
  console.log(JSON.stringify({port, mode, measured:samples}));
}

for (const port of ['document', 'element']) for (const mode of ['release', 'development']) {
  test(port + ' ' + mode + ' settles variable heights and defers extent shrink while pressed', () =>
    withPage(port, mode, page => variableAnchor(page, port, mode), '-variable'));
}

test('discarding prefix correction fails the visible-anchor acceptance', async () => {
  measuredSeed('element', 'release', 'moving-anchor', 'offset=windowOffset(state,key,offset-top)??offset;', '');
  expect(await rejectionMessage(withPage('element', 'release', page => variableAnchor(page, 'element', 'release', [24]),
    '-moving-anchor'))).toMatch(/anchor frame|settled correction/);
});

test('shrinking during a pointer gesture fails the same scrollbar acceptance', async () => {
  measuredSeed('element', 'release', 'shrinking-rail', 'if(!force&&total<before&&(state.scrolling||state.pressed))return;', '');
  expect(await rejectionMessage(withPage('element', 'release', page => variableAnchor(page, 'element', 'release', [24]),
    '-shrinking-rail'))).toMatch('the rail keeps its height while pressed');
});

if(engine==='webkit')test('a native link drag releases the same held extent',async()=>{
  measuredSeed('element','release','lost-drag-end',"'pointercancel','dragend'","'pointercancel'");
  const drag = page => variableAnchor(page,'element','release',[24],380);
  await withPage('element','release',drag,'-variable');
  expect(await rejectionMessage(withPage('element','release',drag,'-lost-drag-end')))
    .toMatch('the rail settles after pointer release');
});
test('walking retained measurements fails the separately counted prefix bound', async () => {
  const anchor = 'state.rowAt=y=>{';
  measuredSeed('element','development','prefix-walk',anchor,
    anchor + 'for(const row of rows)node.windowRowWork.prefix++;');
  expect(await rejectionMessage(withPage('element','development',
    page => variableAnchor(page,'element','development',[840]),'-prefix-walk'))).toMatch(
      'prefix work follows observed rows and band visits');
});

async function invalidateMeasuredRows(page, port, kind, size) {
  await fill(page,size);
  await scroll(page,port,0);
  await frames(page);
  const list = page.getByTestId('list');
  const railHeight = () => list.evaluate(node => node.firstElementChild.offsetHeight);
  const beforeResize = await railHeight();
  const first = page.getByTestId('row-0');
  await first.evaluate(node => { node.style.height = '312px'; });
  await page.waitForFunction(extent =>
    document.querySelector('[data-testid=list]').firstElementChild.offsetHeight > extent + 180,
  beforeResize, { timeout:2000 });
  await scroll(page,port,pitch * 12 + 240 + 12);
  await page.getByTestId('row-12').waitFor();
  await frames(page);
  expect(await first.count(), 'the old measurement is now offscreen').toBe(0);
  const before = await snapshot(page,port,12);
  const estimatedTotal = await railHeight();
  if (kind === 'width') {
    await page.setViewportSize({width:390,height});
  } else {
    await page.evaluate(async () => {
      const face = new FontFace('Window fixture','url(/window-fixture-font.ttf)');
      document.fonts.add(face);
      const loaded = await document.fonts.load('16px "Window fixture"');
      if (!loaded.includes(face)) throw Error('The fixture font did not load');
    });
  }
  await frames(page);
  expect(await railHeight(), 'invalidating layout drops stale offscreen extents').toBeLessThan(estimatedTotal - 150);
  expect(Math.abs((await snapshot(page,port,12)).top - before.top),
    'layout invalidation preserves the visible anchor').toBeLessThanOrEqual(1);
}

for (const kind of ['width','font']) for (const port of ['document','element']) for (const mode of ['release','development']) {
  test(port + ' ' + mode + ' invalidates offscreen extents after ' + kind, async () => {
    for (const size of sizes) {
      await withPage(port,mode,page => invalidateMeasuredRows(page,port,kind,size),'-variable');
    }
  });
}

for (const [kind,anchor] of [
  ['width', /if\((?:\(heights\.width\?\?next\)!==next|width!==undefined&&width!==next)\)reset\(\);/],
  ['font',"fonts.addEventListener('loading',settle,{signal});"],
]) test('retaining stale ' + kind + ' extents fails the invalidation acceptance',async () => {
  measuredSeed('element','release','stale-'+kind,anchor,'');
  expect(await rejectionMessage(withPage('element','release',
    page => invalidateMeasuredRows(page,'element',kind,24),'-stale-'+kind))).toMatch(
      'invalidating layout drops stale offscreen extents');
});

test('using the whole spacer for the edge fails the same paging acceptance', async () => {
  const port = 'document', mode = 'release';
  seed(port, mode, 'end',
    'w.slots.get(len-1)?.firstElementChild?.getBoundingClientRect()',
    'w.rail.getBoundingClientRect()');
  expect(await rejectionMessage(withPage(port, mode, page => edges(page, port), '-end'))).toMatch('Expected: "0"');
});

test('an unrealized row has only its extent until it enters the document', () => withPage('document', 'release', async page => {
  await fill(page, 840);
  await frames(page);
  expect(await page.evaluate(() => document.getElementById('row-839'))).toBeNull();
  await scroll(page, 'document', 100000);
  await frames(page);
  expect(await page.locator('#row-839').count()).toBe(1);
}));

for (const port of ['document', 'element']) for (const mode of ['release', 'development']) {
  test(port + ' ' + mode + ' leaves extent and anchor intact on a real reply abort', () => withPage(port, mode, async page => {
    let offered;
    const request = new Promise(resolve => { offered = resolve; });
    await page.route(replyUrl, route => { offered(route); });
    await fill(page, 84);
    await scroll(page, port, pitch * 6 + 12);
    await frames(page);
    const before = await snapshot(page, port, 6);
    const keys = await mounted(page);
    await click(page, 'request');
    const stale = await request;
    const failed = page.waitForEvent('requestfailed', req => req.url() === replyUrl);
    await click(page, 'cancel');
    expect((await failed).failure()?.errorText).toMatch(/abort|cancel/i);
    await stale.fulfill({ json:{rows:12}, headers:{'access-control-allow-origin':'*'} }).catch(() => {});
    await frames(page);
    expect(await snapshot(page, port, 6)).toEqual(before);
    expect(await mounted(page)).toEqual(keys);
    await page.unroute(replyUrl);
    await page.route(replyUrl, route => route.fulfill({ json:{rows:12}, headers:{'access-control-allow-origin':'*'} }));
    const patches = () => page.locator('[data-testid=list]').evaluate(node => node.windowRowWork?.patches ?? 0);
    const priorPatches = await patches();
    await click(page, 'request');
    await page.waitForFunction(([port, expected]) => {
      const scroller = port === 'document' ? document.scrollingElement : document.querySelector('[data-testid=list]');
      return scroller.scrollHeight === expected;
    }, [port, before.extent + 12 * pitch]);
    await frames(page);
    expect(await snapshot(page, port, 6)).toEqual({ ...before, extent:before.extent + 12 * pitch });
    expect(await mounted(page)).toEqual(keys);
    const touched = await patches() - priorPatches;
    if (mode === 'development') expect(touched).toBeLessThanOrEqual(2 * keys.length);
    else expect(touched).toBe(0);
  }, '-network'));

  test(port + ' ' + mode + ' matches the activated cold publication', async () => {
    let live;
    await withPage(port, mode, async page => {
      await fill(page, 84);
      await scroll(page, port, 0);
      await frames(page);
      live = { rows:await mounted(page), geometry:await snapshot(page, port, 0) };
    });
    const cold = await browser.newPage({ javaScriptEnabled: false, viewport: { width: 420, height } });
    try {
      await cold.goto(server.url + '?case=' + port + '-' + mode + '-baked');
      expect(await cold.locator('[data-testid=row-0]').count(), 'first paint has a row').toBe(1);
      expect((await snapshot(cold, port, 0)).extent).toBe(live.geometry.extent);
    } finally {
      await cold.context().close();
    }
    await withPage(port, mode, async page => {
      await scroll(page, port, 0);
      await frames(page);
      expect({ rows:await mounted(page), geometry:await snapshot(page, port, 0) }).toEqual(live);
      expect(await page.evaluate(() => window.bakedRow === document.querySelector('[data-testid=row-0]')), 'activation adopts the baked row').toBe(true);
    }, '-baked');
  });
}

async function registeredAfterTravel(page) {
  await page.route(replyUrl, route => route.fulfill({ json:{rows:12}, headers:{'access-control-allow-origin':'*'} }));
  await fill(page, 84);
  for (const offset of [pitch * 7, pitch * 20, pitch * 6 + 12]) {
    await scroll(page, 'element', offset);
    await frames(page);
  }
  const before = await snapshot(page, 'element', 6);
  const sent = page.waitForRequest(replyUrl, { timeout:1500 }).catch(() => { throw Error('reply request after routed travel was not issued'); });
  await click(page, 'request');
  await sent;
  await page.waitForFunction(expected => document.querySelector('[data-testid=list]').scrollHeight === expected, before.extent + 12 * pitch);
  await frames(page);
  expect(await snapshot(page, 'element', 6), 'append after routed scroll registration').toEqual({
    ...before, extent:before.extent + 12 * pitch,
  });
}

for (const mode of ['release', 'development']) {
  test('tab-stack ' + mode + ' appends after independently mounted rows retire', () =>
    withPage('element', mode, registeredAfterTravel, '-tabs'));
}

async function stripBack(page) {
  await fill(page, 84);
  await scroll(page, 'element', pitch * 6 + 12);
  await frames(page);
  const strip = page.getByTestId('strip-6');
  await strip.evaluate(node => { node.scrollLeft = 137; });
  expect(await strip.evaluate(node => node.scrollLeft)).toBe(137);
  await click(page, 'detail-6');
  await page.getByTestId('detail').waitFor();
  await page.goBack();
  await strip.waitFor();
  await frames(page);
  const saved = await page.evaluate(() => {
    const strip = document.querySelector('[data-testid=strip-6]');
    const path = [];
    for (let node = strip; node?.dataset.k; node = node.parentElement) path.unshift(node.dataset.k);
    const records = navigation.currentEntry.getState()?.scroll?.nodes ?? [];
    return { offset:strip.scrollLeft, path, records };
  });
  expect(saved.path, 'the route path includes the band rail').toContain('window-rail');
  expect(saved.records, 'the route record includes the keyed strip').toContainEqual(
    [expect.arrayContaining(['window-rail']), 137, 0, expect.anything()]);
  expect(saved.offset, 'Back restores the row strip').toBe(137);
}

for (const mode of ['release', 'development']) {
  test('' + mode + ' saves and restores a strip inside a windowed row', () =>
    withPage('element', mode, stripBack, '-tabs'));
}

function exposeAnchors(html) {
  return once(html, 'function windowRows(node,row){',
    'globalThis.readWindowBand=node=>{const s=windowLists.get(node);if(s?.leading)return [...s.leading.slice(0,3),s.start];};' +
    'globalThis.readWindowOffset=(node,[key,within])=>{const state=windowLists.get(node);if(state)return windowOffset(state,key,within);};' +
    'function windowRows(node,row){');
}
async function anchorRecord(page, port) {
  const list = page.getByTestId('list');
  const read = () => list.evaluate(node => window.readWindowBand(node));
  const restore = anchor => list.evaluate((node, record) => window.readWindowOffset(node, record), anchor);
  expect(await read(), 'empty capture has no anchor').toBeUndefined();
  expect(await restore(['missing', 12, 6]), 'restore waits until an empty list has rows').toBeUndefined();
  await fill(page, 84);
  await scroll(page, port, 6 * pitch + 12);
  await frames(page);
  const anchor = await read();
  expect(anchor, 'the band records its key, inset, offset and index').toEqual([expect.any(String), 12, 6 * pitch + 12, 6]);
  expect(await restore(anchor)).toBe(6 * pitch + 12);
  await click(page, 'prepend');
  await frames(page);
  expect(await restore(anchor), 'restore follows the inserted prefix').toBe(18 * pitch + 12);
  await list.evaluate(node => {
    const row = node.querySelector('[data-testid="row-5"]');
    row.style.height = '116px';
  });
  await frames(page);
  expect(await restore(anchor), 'restore includes a measured prefix correction').toBe(18 * pitch + 32);
  const pending = await list.evaluate(node => {
    document.querySelector('[data-testid=prepend]').click();
    return window.readWindowBand(node);
  });
  expect(pending, 'a prepared prepend leaves the published band record in place')
    .toEqual([anchor[0], 12, 18 * pitch + 32, 18]);
  await frames(page);
  expect(await restore(anchor), 'the settled prefix includes both inserts at the authored height').toBe(30 * pitch + 12);
  await click(page, 'fill-0');
  await frames(page);
  expect(await restore(anchor), 'restore falls back when the key disappeared').toBeUndefined();
}

for (const port of ['document', 'element']) for (const mode of ['release', 'development']) {
  test('' + port + ' ' + mode + ' records the band anchor for route placement', () => {
    changeDocument(port + '-' + mode + '-anchor', '-probe', exposeAnchors);
    return withPage(port, mode, page => anchorRecord(page, port), '-anchor-probe');
  });
}

test('seed refuses a keyless rail', async () => {
  changeDocument('element-release-tabs', '-keyless', html =>
    once(html, "rail.dataset.k='window-rail';", ''));
  expect(await rejectionMessage(withPage('element', 'release', stripBack, '-tabs-keyless'))).toMatch(
    'the route path includes the band rail');
});

test('seed refuses a pixel-only restore after a prepend', async () => {
  changeDocument('element-release-anchor', '-pixel-only', html => exposeAnchors(
    once(html, 'const i=keys.get(key);', 'const i=keys.get(key);if(i>=18)return offsetAt(i-12)+within;')));
  expect(await rejectionMessage(withPage('element', 'release', page => anchorRecord(page, 'element'),
    '-anchor-pixel-only'))).toMatch('restore follows the inserted prefix');
});

async function constrainedPort(page) {
  await fill(page,84);
  await frames(page);
  const list = page.getByTestId('list');
  await list.evaluate(node => { node.scrollTop = 40 * 96; });
  await frames(page);
  const visible = await list.evaluate(node => {
    const port = node.getBoundingClientRect();
    return [...node.querySelectorAll('[data-testid^="row-"]')].find(row => {
      const rect = row.getBoundingClientRect();
      return rect.bottom > port.top && rect.top < port.bottom;
    })?.dataset.testid;
  });
  expect(visible, 'the element port has a row at its offset').toBe('row-40');
}

async function retiredInput(page) {
  await fill(page,84);
  await scroll(page,'element',40 * pitch);
  await frames(page);
  const list = page.getByTestId('list');
  expect(await page.getByTestId('card-80').count()).toBe(1);
  await page.evaluate(() => {
    const saved = document.querySelector('[data-testid=card-80]');
    document.querySelector('[data-testid=fill-24]').click();
    saved.click();
  });
  await frames(page);
  await fill(page,84);
  await scroll(page,'element',40 * pitch);
  await frames(page);
  expect(await page.getByTestId('card-80').textContent(), 'a removed row cannot commit its action').toBe('Card 80');
  expect(await list.count()).toBe(1);
}

function alternateBake(port, mode) {
  const prior = port + '-' + mode + '-shape-baked';
  const fresh = port + '-' + mode + '-new-shape-baked';
  const boundary = '<script>';
  const section = document => {
    const start = document.indexOf('data-k="window-rail"');
    const list = document.indexOf('data-testid="list"');
    const end = document.indexOf('</div></div>', Math.max(start, list));
    if (list < 0 || end < 0) throw Error('need generated list markup');
    return [document.lastIndexOf('<div',list), document.indexOf(boundary,list)];
  };
  changeDocument(fresh, '-prior-markup', html => {
    const [older] = published(prior);
    const [a,b] = section(html);
    const [c,d] = section(older);
    if (b < a || d < c) throw Error('need a script after the baked list');
    return html.slice(0,a) + older.slice(c,d) + html.slice(b);
  });
}

async function differentBake(page) {
  // Wrong adoption can leave the old test ID in place. Check the retained
  // element before looking up any content by its new identity.
  expect(await page.evaluate(() => window.bakedRow?.isConnected), 'a different item is never adopted').toBe(false);
  const row = page.getByTestId('row--12');
  expect(await row.count(), 'the first accepted key replaces the baked identity').toBe(1);
  expect(await row.getByTestId('different-shape').evaluate(node => node.localName),
    'the link child keeps its tag').toBe('a');
}

async function shrinkUnderPointer(page, empty) {
  await fill(page,84);
  await scroll(page,'element',100000);
  await frames(page);
  await page.mouse.move(380,200);
  await page.mouse.down();
  try {
    await fill(page,empty ? 0 : 24);
    await frames(page);
    const settled = await page.getByTestId('list').evaluate((list, empty) => {
      const bounds = list.getBoundingClientRect();
      const tail = list.querySelector('[data-testid="row-23"]')?.getBoundingClientRect();
      return { offset:list.scrollTop, visible:empty ? !list.querySelector('[role=listitem]') :
        !!tail && tail.top < bounds.bottom && tail.bottom > bounds.top };
    },empty);
    expect(settled, 'a shortened source fills the held viewport').toEqual({
      offset: empty ? 0 : 24 * pitch - height, visible:true,
    });
  } finally {
    await page.mouse.up();
  }
}

async function zeroRows(page) {
  await fill(page,84);
  await page.waitForFunction(() => {
    const row = document.querySelector('[data-testid=row-10]');
    return row && row.getBoundingClientRect().top === row.closest('[data-testid=list]').getBoundingClientRect().top;
  }, undefined, {timeout:3000}).catch(error => {
    if (error.name !== 'TimeoutError') throw error;
    throw Error('zero-height rows let the first positive row reach the port');
  });
}

async function hiddenDocument(page) {
  await page.addStyleTag({ content:'html{height:100%;overflow-y:scroll}' });
  const style = await page.addStyleTag({content:'[data-testid=list]{display:none !important}'});
  await fill(page,84);
  await frames(page);
  expect(await mounted(page), 'a hidden rail has no band').toEqual([]);
  await style.evaluate(node => node.remove());
  await frames(page);
  expect(await mounted(page), 'revealing a proven rail mounts the band').toContain(0);
}

async function bottomCorrection(page) {
  await fill(page,24);
  await scroll(page,'element',100000);
  await frames(page);
  const real = () => page.getByTestId('list').evaluate(node => {
    const tail = node.querySelector('[data-testid=row-23]');
    return { offset:node.scrollTop, max:node.scrollHeight-node.clientHeight,
      gap:Math.round(node.getBoundingClientRect().bottom-(tail?.getBoundingClientRect().bottom??0)) };
  });
  const before = await real();
  expect(before.offset).toBe(before.max);
  await page.getByTestId('row-18').evaluate(node => { node.style.height = '60px'; });
  await frames(page);
  const after = await real();
  expect(after.max, 'the measured correction shortened the prefix').toBe(before.max - 36);
  expect(after.offset, 'a clamped bottom offset is applied once').toBe(after.max);
  expect(after.gap).toBe(0);
}

async function prependAtZero(page, port = 'element') {
  await fill(page,84);
  await page.getByTestId('list').evaluate((node, port)=>{
    if(port==='document')window.scrollTo(0,0);
    else node.scrollTop=0;
  },port);
  await frames(page);
  await click(page,'prepend');
  await frames(page);
  expect(await page.getByTestId('list').evaluate((node, port) => port==='document'?scrollY:node.scrollTop,port), 'offset zero suppresses anchoring').toBe(0);
  expect(await page.getByTestId('row--12').count()).toBe(1);
}

const scrollTallWindow = (page, offset) => scroll(page, 'element', offset).then(() => frames(page));

async function fillAndScrollTallWindow(page) {
  await fill(page, 84);
  await page.waitForFunction(
    estimate => document.querySelector('[data-k=window-rail]')?.offsetHeight > estimate,
    84 * pitch, { timeout: 2000 },
  ).catch(cause => {
    throw Error('The first row measurements did not update the tall list extent within 2 seconds', { cause });
  });
  await scrollTallWindow(page, 100000);
  await scrollTallWindow(page, 100000);
}

async function edgeRearm(page) {
  await fillAndScrollTallWindow(page);
  expect(await page.getByTestId('edges').textContent(), 'the laid-out tail reports one edge').toBe('1');
  await scrollTallWindow(page, 0);
  await scrollTallWindow(page, 100000);
  expect(await page.getByTestId('edges').textContent(), 'leaving and returning rearms the same tail').toBe('2');
}

async function fragments(page, port) {
  if(!await page.evaluate(()=>location.hash))await page.evaluate(()=>{location.hash='row-839';});
  await fragmentLanding(page,'row-839');
  await page.evaluate(() => { location.hash = 'row-799'; });
  await fragmentLanding(page,'row-799');
  await page.getByTestId('far-fragment').evaluate(link => link.click());
  await fragmentLanding(page,'row-769');
  await scroll(page,port,0);
  await frames(page);
  expect(await page.locator('#row-769').count()).toBe(0);
  await page.getByTestId('far-fragment').evaluate(link => link.click());
  await fragmentLanding(page,'row-769');
}

for (const mode of ['release','development']) {
  test('' + mode + ' admits only the proven owner', () =>
    withPage('document',mode,constrainedPort,'-constrained'));
  test('' + mode + ' drops a removed row press in the acceptance task', () =>
    withPage('element',mode,retiredInput));
  test('' + mode + ' matches baked item identity and child tag', () => {
    alternateBake('element',mode);
    return withPage('element',mode,differentBake,'-new-shape-baked-prior-markup',rememberBakedRow);
  });
  for (const empty of [false,true]) test('' + mode + ' settles held shrink to ' + (empty ? 'empty' : 'shorter'), () =>
    withPage('element',mode,page => shrinkUnderPointer(page,empty),'-anchor'));
  test('' + mode + ' settles zero-height rows', () =>
    withPage('element',mode,zeroRows,'-zero'));
  test('' + mode + ' bands a proven list on reveal', () =>
    withPage('document',mode,hiddenDocument));
  test('' + mode + ' anchors once after bottom clamp', () =>
    withPage('element',mode,bottomCorrection,'-anchor'));
  test('' + mode + ' inherits anchoring suppression at zero', () =>
    withPage('element',mode,prependAtZero));
  test.serial('' + mode + ' re-arms a laid-out edge when it leaves the band', () =>
    withPage('element',mode,edgeRearm,'-tall'));
  for (const port of ['document','element']) test('' + mode + ' realizes fragments in a ' + port + ' port', () =>
    withPage(port,mode,page=>fragments(page,port),'-fragment-baked'));
}

function observeRowReads(html, seedWalk = false) {
  html = once(html, 'const rows=row.children,pitch=row.windowPitch;', `
    const rows=readWindowRows(row.children),pitch=row.windowPitch;`);
  html = once(html, 'const windowLists=new WeakMap();', `
    const windowLists=new WeakMap(),countedWindowRows=new WeakMap();
    globalThis.windowReads=0;
    function readWindowRows(rows){
      if(!countedWindowRows.has(rows))countedWindowRows.set(rows,new Proxy(rows,{get(target,name){
        if(typeof name==='string'&&/^[0-9]+$/.test(name))windowReads++;
        return Reflect.get(target,name);
      }}));
      return countedWindowRows.get(rows);
    }`);
  return seedWalk ? once(html,'if(!node.isConnected)return;','if(!node.isConnected)return;rows.map(row=>row.key);') : html;
}

async function appendCost(page, size) {
  await fill(page,size);
  for(const offset of [0,6,18,40,64,100,150,200]) {
    if(offset >= size) break;
    await scroll(page,'element',offset * pitch);
    await frames(page);
  }
  await scroll(page,'element',0);
  await frames(page);
  const read = () => page.getByTestId('list').evaluate(node => ({
    ...node.windowRowWork, reads:windowReads,
  }));
  const before = await read();
  const started = performance.now();
  await scroll(page,'element',6 * pitch);
  await frames(page);
  const scrolled = await read();
  expect(scrolled.reads - before.reads,'one band never walks the retained source').toBeLessThan(64);
  await click(page,'append');
  await frames(page);
  const after = await read();
  expect(after.reads - scrolled.reads,'an append discovers the next array once').toBeLessThanOrEqual(size + 12 + 96);
  const steps = 1 + Math.ceil(Math.log2(size + 13));
  expect(after.prefix - scrolled.prefix,'append prefix work does not revisit retained measurements').toBeLessThanOrEqual(steps * 28);
  expect(after.discovered-scrolled.discovered,'the append performs one key discovery').toBe(size+12);
  expect(after.reindexed-scrolled.reindexed,'only appended positions reach the prefix update').toBe(12);
  console.log(JSON.stringify({operation:'append',size,accesses:after.reads-scrolled.reads,
    discovered:after.discovered-scrolled.discovered,reindexed:after.reindexed-scrolled.reindexed,
    prefix:after.prefix-scrolled.prefix,elapsedMs:performance.now()-started}));
}

test('one discovery and bounded prefix work for an append', async () => {
  for (const size of [84,840]) {
    changeDocument('element-development-variable','-count-' + size,html => observeRowReads(html));
    await withPage('element','development',page => appendCost(page,size),'-variable-count-' + size);
  }
});

test('seed catches a full key walk during a band', async () => {
  changeDocument('element-development-variable','-walk-band',html => observeRowReads(html,true));
  expect(await rejectionMessage(withPage('element','development',page => appendCost(page,840),'-variable-walk-band')))
    .toMatch('one band never walks the retained source');
});

registerKeptHeights({ withPage, changeDocument, click, frames, scroll, engine });
registerCaptureCases({ withPage, changeDocument, engine });
registerCaptureJourneys({ withPage, changeDocument, engine });
registerRouteReadings({ withPage, changeDocument, engine });

test('seed refuses a document window in a constrained column', async () => {
  // Recreate a wrongly admitted publication by constraining the same window's owner.
  expect(await rejectionMessage(withPage('document','release',async page => {
    await page.addStyleTag({content:'div:has(>[data-testid=list]){height:480px !important}'});
    await constrainedPort(page);
  }))).toMatch('the element port has a row at its offset');
});

test('seed drops a removed row only on the band frame', async () => {
  seed('element','release','stale-press',
    'windowPatchBand(state,rows,keys);','{}');
  expect(await rejectionMessage(withPage('element','release',retiredInput,'-stale-press'))).toMatch(
    'a removed row cannot commit its action');
});

test('seed adopts a row at the wrong item position', async () => {
  alternateBake('element','release');
  const key = 'element-release-new-shape-baked-prior-markup';
  changeDocument(key,'-position-only',html => once(html,
    'key===undefined||key!==windowItemKey(row.key)||', ''));
  // Keep only the identity mismatch when exercising the identity check.
  changeDocument(key + '-position-only','-same-shape',html => once(html,
    '||!windowShape(slot.firstElementChild,row)', ''));
  expect(await rejectionMessage(withPage('element','release',differentBake,'-new-shape-baked-prior-markup-position-only-same-shape',
    rememberBakedRow))).toMatch('a different item is never adopted');
});

function rememberBakedRow() {
  const observer = new MutationObserver(() => {
    const row = document.querySelector('[data-testid=row-0]');
    if (row) { window.bakedRow = row; observer.disconnect(); }
  });
  observer.observe(document,{childList:true,subtree:true});
}

function wrongBakedTag(html){
  const opening = html.match(/<button[^>]*data-testid="card-0"[^>]*>/)?.[0];
  if(!opening)throw Error('the baked row needs its first button');
  const start = html.indexOf(opening), close=html.indexOf('</button>',start);
  if(close<0)throw Error('the baked button needs its closing tag');
  return html.slice(0,start) + opening.replace('<button','<a href="#wrong-tag"') +
    html.slice(start+opening.length,close) + '</a>' + html.slice(close+9);
}
async function bakedTag(page){
  expect(await page.getByTestId('card-0').evaluate(node => node.localName),'a baked child keeps the accepted tag').toBe('button');
}
for(const mode of ['release','development'])test(''+mode+' rejects a baked child of the wrong tag',()=>{
  changeDocument('element-'+mode+'-shape-baked','-tag',wrongBakedTag);
  return withPage('element',mode,bakedTag,'-shape-baked-tag',rememberBakedRow);
});
test('seed reuses a child of the wrong tag',async()=>{
  changeDocument('element-release-shape-baked','-tag-blind',html=>once(wrongBakedTag(html),
    '||!windowShape(slot.firstElementChild,row)',''));
  expect(await rejectionMessage(withPage('element','release',bakedTag,'-shape-baked-tag-blind',rememberBakedRow)))
    .toMatch('a baked child keeps the accepted tag');
});

test('seed defers a deleted anchor while the pointer is held',async()=>{
  changeDocument('element-release-anchor','-held-shrink',html=>once(html,
    'state.publish(offsetAt(rows.length),true);',
    'state.publish(offsetAt(rows.length));'));
  expect(await rejectionMessage(withPage('element','release',page=>shrinkUnderPointer(page,false),'-anchor-held-shrink')))
    .toMatch('a shortened source fills the held viewport');
});

test('seed drops a measured zero',async()=>{
  changeDocument('element-release-zero','-dropped-height',html=>once(html,
    '(height>0||entry.target.getClientRects().length)','height>0'));
  expect(await rejectionMessage(withPage('element','release',zeroRows,'-zero-dropped-height')))
    .toMatch('zero-height rows let the first positive row reach the port');
});

test('seed observes only the document port',async()=>{
  seed('document','release','unobserved-rail','observer.observe(rail);','');
  expect(await rejectionMessage(withPage('document','release',hiddenDocument,'-unobserved-rail')))
    .toMatch('revealing a proven rail mounts the band');
});

test('seed applies a second delta after the browser clamps',async()=>{
  changeDocument('element-release-anchor','-double-clamp',html=>once(html,
    "rail.style.height=total+'px';",
    '$&if(total<before)scrollTarget.scrollBy(0,total-before);'));
  expect(await rejectionMessage(withPage('element','release',bottomCorrection,'-anchor-double-clamp')))
    .toMatch('a clamped bottom offset is applied once');
});
for(const mode of ['release','development'])test(''+mode+' keeps document scroll at zero',()=>
  withPage('document',mode,page=>prependAtZero(page,'document')));
test('seed anchors a prepend at zero',async()=>{
  seed('element','release','anchors-at-zero','&&key!==undefined&&actual>0){','&&key!==undefined){');
  expect(await rejectionMessage(withPage('element','release',prependAtZero,'-anchors-at-zero')))
    .toMatch('offset zero suppresses anchoring');
});

async function offPortTail(page){
  const displaced=await page.addStyleTag({content:'[data-testid=row-83]{transform:translateY(-1200px) !important}'});
  await fillAndScrollTallWindow(page);
  const tailBottomFromPortTop = await page.getByTestId('row-83').evaluate(row =>
    row.getBoundingClientRect().bottom - row.closest('[data-testid=list]').getBoundingClientRect().top);
  expect(tailBottomFromPortTop).toBeLessThan(0);
  expect(await page.getByTestId('edges').textContent(),'a displaced tail has no laid-out edge').toBe('0');
  await displaced.evaluate(node=>node.remove());
  await scrollTallWindow(page, 0);
  await scrollTallWindow(page, 100000);
  expect(await page.getByTestId('edges').textContent(),'the tail reports when its rect enters the port').toBe('1');
}
for(const mode of ['release','development'])test(''+mode+' reads the tail rectangle',()=>
  withPage('element',mode,offPortTail,'-tall'));

async function laidOutVisibility(page, port = 'element') {
  await fill(page,84);
  await frames(page);
  expect(await page.getByTestId('starts').textContent(),'the leading laid-out edge reports once').toBe('1');
  const displaced=await page.addStyleTag({content:'[data-testid=row-0],[data-testid=row-83]{transform:translateY(-1200px) !important}'});
  await scroll(page,port,20);
  await frames(page);
  expect(await page.getByTestId('first').textContent(),'the first visible key comes from its rect').toBe('1');
  expect(await page.getByTestId('within').textContent(),'the visible row starts below the leading edge').toBe('-111');
  for(let i=0;i<2;i++){
    await scroll(page,port,100000);
    await frames(page);
  }
  expect(await page.getByTestId('row-83').count(),'the displaced tail is realized').toBe(1);
  expect(await page.getByTestId('intersects').textContent(),'an off-port tail does not intersect').toBe('no');
  await displaced.evaluate(node=>node.remove());
  await scroll(page,port,100000);
  await frames(page);
  const visible = await page.getByTestId('row-83').evaluate((row,port)=>{
    const box=row.getBoundingClientRect(),clip=port==='document'?{top:0,bottom:innerHeight}:
      row.closest('[data-testid=list]').getBoundingClientRect();
    return box.bottom>clip.top&&box.top<clip.bottom;
  },port);
  expect(visible,'the tail rectangle enters the port').toBe(true);
  await page.waitForFunction(()=>document.querySelector('[data-testid=intersects]').textContent==='yes',undefined,{timeout:1200});
  if(port==='document')await page.evaluate(()=>window.scrollTo(0,0));
  else await scroll(page,port,0);
  await frames(page);
  expect(await page.getByTestId('starts').textContent(),'the same leading edge does not report a second time').toBe('1');
  await click(page,'prepend');
  await frames(page);
  expect(await page.getByTestId('starts').textContent(),'a prepend re-arms the leading edge').toBe('2');
}

for(const port of ['document','element'])for(const mode of ['release','development'])
  test(''+port+' '+mode+' reports the leading edge and visible geometry',()=>{
    return withPage(port,mode,page=>laidOutVisibility(page,port),'-visibility-events');
  });

test.serial('seed leaves an unchanged window tail spent after exit',async()=>{
  changeDocument('element-release-tall','-tail-exit',html=>once(html,
    'if(!within&&(b!==0||!w.slots.has(len-1))&&(w.scrolling!==1||b?.bottom<=top-before))armed=true;', ''));
  expect(await rejectionMessage(withPage('element','release',edgeRearm,'-tall-tail-exit')))
    .toMatch('leaving and returning rearms the same tail');
});

for(const [name,anchor,replacement,failure] of [
  ['start-uses-tail','w.slots.get(start?0:len-1)','w.slots.get(len-1)','the leading laid-out edge reports once'],
  ['indexed-first','||rect.bottom<=top','','the first visible key comes from its rect'],
  ['unseen-is-visible','isIntersecting:entry.isIntersecting','isIntersecting:true','an off-port tail does not intersect'],
])test('seed refuses '+name,async()=>{
  changeDocument('element-release-visibility-events','-'+name,html=>once(html,anchor,replacement));
  expect(await rejectionMessage(withPage('element','release',laidOutVisibility,'-visibility-events-'+name))).toMatch(failure);
});

for (const [port, suffix, anchor, replacement, hash] of [
  ['element','-fragment-cold-baked','windowBand(state.node,state,index);','','#row-839'],
  ['document','-fragment-baked','row.attrs.id===id||row.children?.some(child=>windowFragmentRow(child,id))','row.attrs.id===id',''],
]) test('seed leaves a fragment unrealized in the ' + port + ' port',async()=>{
  changeDocument(port+'-release'+suffix,'-unrealized',html=>once(html,anchor,replacement));
  expect(await rejectionMessage(withPage(port,'release',page=>fragments(page,port),suffix+'-unrealized',undefined,hash)))
    .toMatch('the fragment realizes and lands on its row');
});

test('omits the fragment door without item-dependent ids',()=>{
  for(const mode of ['release','development']) {
    const [html]=published('element-'+mode+'-no-ids');
    expect(html).not.toContain('function windowQueueFragment');
    expect(html).not.toContain('scrollIntoView');
    expect(html).toContain('function windowBand');
    const [noRoutes]=published('element-'+mode+'-fragment-cold-baked');
    expect(noRoutes).not.toContain('function windowAnchor');
    expect(noRoutes).not.toContain('function windowOffset');
  }
});

for (const [port,suffix] of [['element',''],['document','-fragment-baked']]) {
  test(port+' searches one accepted source per fragment',async()=>{
    for(const size of [84,840])await withPage(port,'development',
      page=>fragmentCost(page,size,port,fill,frames),suffix);
  });
}
test('seed repeats fragment descendant discovery',async()=>{
  changeDocument('document-development-fragment-baked','-repeat',html=>once(html,
    'return row.attrs.id===id||row.children?.some(child=>windowFragmentRow(child,id,work));',
    'return row.attrs.id===id||row.children?.some(child=>windowFragmentRow(child,id,work))||row.children?.some(child=>windowFragmentRow(child,id,work));'));
  expect(await rejectionMessage(withPage('document','development',page=>fragmentCost(page,84,'document',fill,frames),
    '-fragment-baked-repeat'))).toMatch('a fragment visits each descendant at most once');
});

for(const port of ['element','document'])for(const mode of ['release','development'])
  test(''+port+' '+mode+' lands on the fragment at document load',()=>
    withPage(port,mode,page=>fragments(page,port),'-fragment-cold-baked',undefined,'#row-839'));

for(const port of ['element','document'])for(const mode of ['release','development'])
  test(''+port+' '+mode+' opens a routed fragment at document load',()=>
    withPage(port,mode,async page=>{
      await page.waitForFunction(()=>!!navigation.currentEntry?.getState()?.router);
      expect(await page.evaluate(()=>location.hash)).toBe('#row-839');
      await fragmentLanding(page,'row-839');
    },'-fragment-baked',undefined,'#row-839'));

test('seed replays retained measurements after an append',async()=>{
  changeDocument('element-development-variable','-rebuild-tree',html=>observeRowReads(once(html,
    'dirty.clear();\n',
    'dirty.clear();if(before!==after){tree.clear();for(const [key,height]of heights)adjust(state.keys.get(key),undefined,height);}\n')));
  expect(await rejectionMessage(withPage('element','development',page=>appendCost(page,840),'-variable-rebuild-tree')))
    .toMatch('append prefix work does not revisit retained measurements');
});

function countPresentedGeometry(){
  window.presentedGeometry={rects:0,observed:0,entries:0};
  const nativeRect=Element.prototype.getBoundingClientRect;
  Element.prototype.getBoundingClientRect=function(){
    if(this.dataset?.testid?.startsWith('row-'))window.presentedGeometry.rects++;
    return nativeRect.call(this);
  };
  const NativeObserver=IntersectionObserver;
  window.IntersectionObserver=class extends NativeObserver{
    constructor(callback,options){
      super((entries,observer)=>{window.presentedGeometry.entries+=entries.length;callback(entries,observer);},options);
    }
    observe(target){window.presentedGeometry.observed++;return super.observe(target);}
  };
}
async function visibilityCost(page,port,size){
  await fill(page,size);
  await frames(page);
  await page.evaluate(()=>{window.presentedGeometry={rects:0,observed:0,entries:0};});
  const started=performance.now();
  await scroll(page,port,792);
  await frames(page);
  const work=await page.evaluate(()=>window.presentedGeometry);
  expect(work.rects,'visible reports read the realized band').toBeGreaterThan(0);
  expect(work.rects,'visible reports read at most four bands').toBeLessThanOrEqual(36);
  expect(work.observed,'observers attach only to the entering band').toBeLessThanOrEqual(12);
  expect(work.entries,'observer callbacks stay within two bands').toBeLessThanOrEqual(24);
  console.log(JSON.stringify({operation:'visible reports',port,size,...work,elapsedMs:performance.now()-started}));
}
test('visible reports and observation scale with the presented band',async()=>{
  for(const port of ['document','element']){
    for(const size of [84,840])await withPage(port,'development',page=>visibilityCost(page,port,size),
      '-visibility-events',countPresentedGeometry);
  }
});
test('seed repeats layout reads on every realized row',async()=>{
  changeDocument('element-development-visibility-events','-reads',html=>once(html,
    'for(const [i,slot]of slots){\n    if(i>=index)continue;',
    'for(const [i,slot]of slots){for(let k=0;k<12;k++)slot.firstElementChild.getBoundingClientRect();\n    if(i>=index)continue;'));
  expect(await rejectionMessage(withPage('element','development',page=>visibilityCost(page,'element',840),
    '-visibility-events-reads',countPresentedGeometry))).toMatch('visible reports read at most four bands');
});
