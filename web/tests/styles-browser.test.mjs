// The style table against Chrome (web/src/styles.rs). The cases come from the
// table: every printed row at each representative value of its printer, lowered
// by the real build from one Contract fixture. In one page each generated element
// stands beside a literal reference rule, in identical containers. Their declared
// styles, inherited test property, boxes and paint effects must agree. One run
// reports every case that differs. EXACT_STYLES_RECORD=1 writes the verdicts to
// web/tests/styles-chrome.json, which the blocking slice holds the build to.
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdtempSync, rmSync, readFileSync, writeFileSync } from 'node:fs';
import { decodePng } from '../../tools/browser/png.mjs';
import { fixtureReady } from './support/browser.mjs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { publicationStyle, styleDifferences } from './support/publication-style.mjs';

const root = resolve(import.meta.dir, '../..');
let browser, session, temp, data, version, comparedEffects;

const send = (method, params = {}) => browser.cdp.send(method, params, session);
const evaluate = async expression => {
  const result = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
  if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
  return result.result.value;
};

beforeAll(async () => {
  temp = mkdtempSync(resolve(tmpdir(), 'exact-styles-'));
  const out = resolve(temp, 'cases.json');
  const cargo = Bun.spawnSync(['cargo', 'test', '-q', '-p', 'exact-static-web', '--lib', 'styles_cases_for_the_browser', '--', '--ignored'],
    { cwd: root, env: { ...process.env, EXACT_STYLES_CASES: out }, stdout: 'inherit', stderr: 'inherit' });
  if (cargo.exitCode !== 0) throw new Error('the style cases did not build');
  data = JSON.parse(readFileSync(out, 'utf8'));
  if (!process.env.CHROME && process.platform === 'darwin') process.env.CHROME = '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome';
  const { cdpBrowser } = await import('../../tools/browser/launch.mjs');
  browser = await cdpBrowser();
  ({ sessionId: session } = await browser.page('about:blank'));
  version = (await browser.cdp.send('Browser.getVersion')).product;
  console.info('clamp support: ' + JSON.stringify(await evaluate(`({standard:CSS.supports('line-clamp','2'),legacy:CSS.supports('-webkit-line-clamp','2')})`)));
  await send('Emulation.setDeviceMetricsOverride', { width: 1200, height: 800, deviceScaleFactor: 1, mobile: false });
  await evaluate(`document.open();document.write(${JSON.stringify(data.page)});document.close();true`);
  expect(await evaluate('document.scripts.length'), 'constant styles ship no script').toBe(0);
}, 120000);

afterAll(async () => {
  await browser?.close();
  if (temp) rmSync(temp, { recursive: true, force: true });
});

// In the page: each generated element (styled by `mutate[testid]` where a seed
// names it) beside its reference and a baseline of the shared declarations alone.
async function compare(cases, mutate, publicationStyle, styleDifferences) {
  const svgNS = 'http://www.w3.org/2000/svg';
  const pixelRows = /^(fill|stroke|stop|paint_order|clip_rule|vector_effect|marker_|svg_mask|mask_type|flood|lighting|color_interpolation_filters)/;
  const geometry = new Set(['cx', 'cy', 'r', 'x', 'y', 'rx', 'ry']);
  const read = (e, property) => {
    const b = e.getBoundingClientRect(), c = e.closest('[data-box]').getBoundingClientRect();
    return {
      style: publicationStyle(e, [property]),
      box: e.getClientRects().length ? [b.x - c.x, b.y - c.y, b.width, b.height] : null,
    };
  };
  const pixels = async root => {
    const img = new Image();
    img.src = 'data:image/svg+xml,' + encodeURIComponent(new XMLSerializer().serializeToString(root));
    await img.decode();
    const canvas = document.createElement('canvas'); canvas.width = 200; canvas.height = 120;
    const ctx = canvas.getContext('2d'); ctx.drawImage(img, 0, 0);
    let hash = 2166136261;
    for (const n of ctx.getImageData(0, 0, 200, 120).data) hash = Math.imul(hash ^ n, 16777619);
    return hash >>> 0;
  };
  const box = (e, c, parentStyle) => {
    const holder = document.createElement('div'); holder.dataset.box = '';
    holder.style.cssText = 'position:fixed;left:0;top:0;display:flex;width:240px;height:160px;background:white;color:black;font:16px serif;z-index:100000';
    if (e.namespaceURI === svgNS) {
      const root = document.createElementNS(svgNS, 'svg');
      root.setAttribute('width', '200'); root.setAttribute('height', '120');
      root.innerHTML = '<defs><marker id="target" markerWidth="10" markerHeight="10" refX="5" refY="5"><circle cx="5" cy="5" r="4" fill="red"/></marker></defs>';
      if (c.style === 'svg_mask' || c.style === 'mask_type') root.innerHTML = '<defs><mask id="target"><rect width="120" height="100" fill="gray"/></mask></defs>';
      const group = document.createElementNS(svgNS, 'g');
      group.setAttribute('style', parentStyle); group.append(e); root.append(group); holder.append(root);
      if (e.localName === 'circle') for (const [p, v] of Object.entries({cx:60, cy:50, r:20})) e.setAttribute(p, v);
      if (e.localName === 'rect') for (const [p, v] of Object.entries({x:30, y:20, width:80, height:60})) e.setAttribute(p, v);
      if (c.style === 'clip_rule') {
        const clip = document.createElementNS(svgNS, 'clipPath'); clip.id = 'paint'; clip.setAttribute('style', parentStyle); clip.append(e); root.querySelector('defs').append(clip);
        const rect = document.createElementNS(svgNS, 'rect'); rect.setAttribute('width', '160'); rect.setAttribute('height', '100'); rect.setAttribute('fill', 'red'); rect.setAttribute('clip-path', 'url(#paint)'); root.append(rect);
      }
      if (c.style === 'stroke_dashoffset') e.setAttribute('stroke-dasharray', '5 7');
      if (e.localName === 'mask') {
        e.id = 'paint'; e.innerHTML = '<rect width="120" height="100" fill="gray"/>';
        root.querySelector('defs').append(e);
        const rect = document.createElementNS(svgNS, 'rect'); rect.setAttribute('width', '160'); rect.setAttribute('height', '100'); rect.setAttribute('fill', 'red'); rect.setAttribute('mask', 'url(#paint)'); root.append(rect);
      }
      if (e.localName === 'stop') {
        const gradient = document.createElementNS(svgNS, 'linearGradient'); gradient.id = 'paint'; gradient.append(e); root.querySelector('defs').append(gradient);
        const rect = document.createElementNS(svgNS, 'rect'); rect.setAttribute('width', '160'); rect.setAttribute('height', '100'); rect.setAttribute('fill', 'url(#paint)'); root.append(rect);
      }
      if (/^(stroke|paint_order|vector_effect)/.test(c.style)) {
        if (c.css !== 'stroke') e.setAttribute('stroke', 'blue');
        if (c.css !== 'stroke-width') e.setAttribute('stroke-width', '8');
        if (c.css !== 'fill') e.setAttribute('fill', 'red');
        if (c.style === 'vector_effect') group.setAttribute('transform', 'scale(1.5)');
      }
    } else {
      const parent = document.createElement('div'); parent.style.cssText = 'display:flex;align-items:flex-start;width:240px;height:160px;' + parentStyle;
      parent.append(e); holder.append(parent);
    }
    document.body.append(holder);
    return holder;
  };
  const setup = (e, c) => {
    if (c.style === 'line_clamp') {
      e.textContent = 'one two three four five six seven eight nine ten eleven twelve thirteen fourteen';
      e.style.width = '110px'; e.style.font = '16px/20px monospace'; e.style.flexShrink = '0';
    }
    if (/^grid_(template|auto|column|row)/.test(c.style)) {
      e.style.display = 'grid'; e.style.width = '200px'; e.style.height = '100px';
    }
    if (c.style === 'pointer_events' || c.style === 'clip_path') { e.style.width = '80px'; e.style.height = '60px'; }
    if (c.style === 'scroll_snap_type' || c.style === 'scroll_snap_align') {
      e.innerHTML = ''; e.style.width = '120px'; e.style.height = '60px'; e.style.overflow = 'scroll'; e.style.display = 'block'; e.style.flexShrink = '0';
      const track = document.createElement('div'); track.style.cssText = 'display:flex;width:600px;height:300px';
      for (let i = 0; i < 5; i++) {
        const item = document.createElement('div'); item.style.cssText = 'flex:none;width:120px;height:300px;scroll-snap-align:start';
        if (c.style === 'scroll_snap_align') item.style.scrollSnapAlign = e.style.scrollSnapAlign;
        track.append(item);
      }
      if (c.style === 'scroll_snap_align') e.style.scrollSnapType = 'both mandatory';
      e.append(track);
    }
  };
  const effects = async (e, c) => {
    const out = {};
    if (typeof e.getBBox === 'function') {
      const b = e.getBBox(); out.svgBox = [b.x, b.y, b.width, b.height];
    }
    if (/^(flood|lighting|color_interpolation_filters)/.test(c.style)) {
      // Filter primitives are a native paint probe for the emitted values;
      // this does not claim the node table projects a filter primitive.
      const probe = document.createElementNS(svgNS, 'svg'); probe.setAttribute('width', '200'); probe.setAttribute('height', '120');
      probe.style.color = getComputedStyle(e).color;
      const defs = document.createElementNS(svgNS, 'defs'), filter = document.createElementNS(svgNS, 'filter');
      filter.id = 'paint'; filter.setAttribute('filterUnits', 'userSpaceOnUse');
      for (const [p, v] of Object.entries({x:0, y:0, width:200, height:120})) filter.setAttribute(p, v);
      const primitive = document.createElementNS(svgNS, c.style.startsWith('flood') ? 'feFlood' : c.style === 'lighting_color' ? 'feDiffuseLighting' : 'feGaussianBlur');
      if (c.style === 'lighting_color') {
        const light = document.createElementNS(svgNS, 'feDistantLight'); light.setAttribute('azimuth', '45'); light.setAttribute('elevation', '60'); primitive.append(light);
      }
      if (c.style === 'color_interpolation_filters') primitive.setAttribute('stdDeviation', '8');
      primitive.style.setProperty(c.css, getComputedStyle(e).getPropertyValue(c.css));
      filter.append(primitive); defs.append(filter); probe.append(defs);
      const content = document.createElementNS(svgNS, 'g'); content.setAttribute('filter', 'url(#paint)');
      content.innerHTML = '<rect x="10" y="10" width="80" height="80" fill="red"/><rect x="90" y="10" width="80" height="80" fill="lime"/>';
      probe.append(content); out.paint = await pixels(probe);
    } else if (pixelRows.test(c.style) || geometry.has(c.style)) out.paint = await pixels(e.closest('svg'));
    if (c.style === 'line_clamp') out.lines = e.clientHeight / 20;
    if (/^grid_/.test(c.style)) out.tracks = [getComputedStyle(e).gridTemplateColumns, getComputedStyle(e).gridTemplateRows];
    if (c.style === 'pointer_events') {
      const b = e.getBoundingClientRect(); out.hit = e.contains(document.elementFromPoint(b.x + 5, b.y + 5));
    }
    if (c.style === 'clip_path') {
      out.hits = [];
      for (const width of [80, 160]) {
        e.style.width = width + 'px';
        const box = e.getBoundingClientRect();
        for (const [x, y] of [[2, 2], [0.25 * width, 15], [0.5 * width, 30], [width - 2, 58]]) {
          out.hits.push(e.contains(document.elementFromPoint(box.x + x, box.y + y)));
        }
      }
    }
    if (c.style.startsWith('scroll_snap_')) { e.scrollTo(173, 117); await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))); out.scroll = [e.scrollLeft, e.scrollTop]; }
    return out;
  };
  const differs = {}, observations = {};
  for (const c of cases) {
    const original = document.querySelector(`[data-testid="${c.testid}"]`);
    const modes = ['set', ...(!c.absent && c.inherited ? ['inherited'] : [])];
    for (const mode of modes) {
      const snapshots = [];
      for (const side of ['generated', 'reference']) {
        const e = original.cloneNode(true);
        if (side === 'reference') e.removeAttribute('class');
        const style = side === 'generated' ? (mutate[c.testid] ?? c.generated) : c.reference;
        e.setAttribute('style', mode === 'set' ? style : c.base);
        const holder = box(e, c, mode === 'inherited' ? style : '');
        setup(e, c);
        const observed = await effects(e, c);
        if (side === 'reference' && mode === 'set' && c.style === 'line_clamp' && !c.absent && c.expected !== 'none' && observed.lines !== Number(c.expected))
          throw new Error(`${c.key}: literal clamp exposes ${observed.lines} lines, expected ${c.expected}`);
        snapshots.push({nodes: [e, ...e.querySelectorAll('*')].map(node => read(node, c.css)), effects: observed});
        holder.remove();
      }
      const key = mode === 'set' ? c.key : `${c.key}:${mode}`;
      observations[key] = snapshots[0].effects;
      const [actual, expected] = snapshots;
      const found = [];
      if (actual.nodes.length !== expected.nodes.length) found.push(`nodes: ${actual.nodes.length} against ${expected.nodes.length}`);
      for (const [i, {style, box}] of actual.nodes.entries()) {
        const reference = expected.nodes[i];
        if (!reference) continue;
        for (const change of styleDifferences(style, reference.style)) {
          found.push(`${i}:${change.property} ${change.actual} against ${change.expected}`);
        }
        if (JSON.stringify(box) !== JSON.stringify(reference.box)) found.push(`${i}:box ${box} against ${reference.box}`);
      }
      if (JSON.stringify(actual.effects) !== JSON.stringify(expected.effects)) {
        found.push(`effects: ${JSON.stringify(actual.effects)} against ${JSON.stringify(expected.effects)}`);
      }
      if (found.length) differs[key] = found;
    }
  }
  return { differs, observations };
}

const run = (cases, mutate = {}) => evaluate(
  `(${compare})(${JSON.stringify(cases)},${JSON.stringify(mutate)},${publicationStyle},${styleDifferences})`);

test('every printed style row matches a literal reference rule in Chrome', async () => {
  const refused = data.cases.filter(c => c.refused !== null);
  const compared = data.cases.filter(c => c.generated !== null);
  const { differs, observations } = await run(compared);
  comparedEffects = observations;
  console.info(`styles: ${data.cases.length} cases over ${new Set(data.cases.map(c => c.style)).size} rows; ${compared.length} compared, ` +
    `${Object.keys(differs).length} differ, ${refused.length} refused, ${data.cases.length - compared.length - refused.length} unauthorable, ` +
    `${data.unprinted.length} rows not printed; ${version}`);
  const uncovered = [...new Set(data.cases.map(c => c.style))].filter(style => compared.filter(c => c.style === style && !c.absent).length < 2);
  const failures = [...uncovered.map(r => `${r}: fewer than two accepted values`), ...refused.map(c => `${c.key}: refused: ${c.refused}`), ...Object.entries(differs).map(([k, d]) => `${k}: ${d.join('; ')}`)];
  expect(failures, failures.join('\n')).toEqual([]);
  if (process.env.EXACT_STYLES_RECORD === '1') {
    const cases = Object.fromEntries(compared.map(c => [c.key,
      { generated: c.generated, same: true, absent: c.absent, inherited: c.inherited }]));
    writeFileSync(resolve(root, 'web/tests/styles-chrome.json'), JSON.stringify({ cases }, null, 1) + '\n');
  }
}, 120000);

test('every style row the web does not print says why', () => {
  const silent = data.unprinted.filter(r => !(r.behaviour ?? r.not_yet)?.trim());
  expect(silent).toEqual([]);
  expect(data.unprinted.length + new Set(data.cases.map(c => c.style)).size).toBeGreaterThan(200);
});

test('all retained style mutations differ in Chrome', async () => {
  const mutate = {}, seeded = {};
  for (const s of data.seeds) {
    const c = data.cases.find(c => c.key === s.key);
    expect(c?.generated, `${s.seed}: ${s.key} is generated`).toContain(s.from);
    expect(c.generated.split(s.from).length - 1, `${s.seed}: exactly one anchor`).toBe(1);
    mutate[c.testid] = c.generated.replace(s.from, s.to);
    seeded[s.key] = s.seed;
  }
  const seededCases = data.cases.filter(c => c.generated !== null && mutate[c.testid] !== undefined);
  const { differs } = await run(seededCases, mutate);
  for (const [key, seed] of Object.entries(seeded)) expect(differs[key], `${seed} is refused`).toBeDefined();
}, 120000);

test('changing one published colour names the computed property', async () => {
  const c = data.cases.find(c => c.key === 'background_color="#ff0000"');
  const anchor = 'background-color:#ff0000';
  expect(c.generated.split(anchor)).toHaveLength(2);
  const { differs } = await run([c], { [c.testid]: c.generated.replace(anchor, 'background-color:#00ff00') });
  expect(differs[c.key]).toContain('0:background-color rgb(0, 255, 0) against rgb(255, 0, 0)');
  console.info('STYLE_CENSUS_SEED', JSON.stringify(differs[c.key]));
});


test('every SVG paint and geometry probe changes pixels across accepted values', () => {
  const paint = /^(fill|stroke|stop|paint_order|clip_rule|vector_effect|marker_|svg_mask|mask_type|flood|lighting|color_interpolation_filters)/;
  const geometry = new Set(['cx', 'cy', 'r', 'x', 'y', 'rx', 'ry']);
  const rows = new Map();
  for (const c of data.cases.filter(c => c.generated !== null && !c.absent && (paint.test(c.style) || geometry.has(c.style)))) {
    if (!rows.has(c.style)) rows.set(c.style, new Set());
    rows.get(c.style).add(comparedEffects[c.key]?.paint);
  }
  const inactive = [...rows].filter(([, values]) => values.has(undefined) || values.size < 2).map(([row]) => row);
  expect(inactive, `paint and geometry probes must observe changed pixels: ${inactive.join(', ')}`).toEqual([]);
});

import './shadow-browser.test.mjs';
import './keyframes-browser.test.mjs';

test('SVG pattern tiles stay aligned through pan, zoom and resize', async () => {
  const fixture = Bun.spawn(['cargo', 'test', '--locked', '-q', '-p', 'exact-static-web',
    '--test', 'dimensions', 'svg_pattern_lengths_reach_the_tile_attributes'], {
    cwd: root, env: {...process.env, EXACT_DIMENSION_SHEET: temp}, stdout: 'inherit', stderr: 'inherit',
  });
  expect(await fixture.exited).toBe(0);
  for (const mode of ['release', 'development']) {
    const page = Bun.file(resolve(temp, 'pattern-' + mode + '.html'));
    using server = Bun.serve({hostname:'127.0.0.1',port:0,fetch:() => new Response(page)});
    const url = server.url.href;
    const {targetId, sessionId} = await browser.page(url);
    const call = (name, params) => browser.cdp.send(name, params, sessionId);
    const evaluate = async expression => {
      const result = await call('Runtime.evaluate', {expression, returnByValue: true, awaitPromise: true});
      if (result.exceptionDetails) throw Error(JSON.stringify(result.exceptionDetails));
      return result.result.value;
    };
    try {
      const resize = width => call('Emulation.setDeviceMetricsOverride', {width, height: 240, deviceScaleFactor: 1, mobile: false});
      const click = id => evaluate("document.querySelector('[data-testid=" + id + "]').click()");
      await resize(480);
      await fixtureReady({evaluate}, url, "document.readyState==='complete' && !!document.querySelector('pattern')");
      await evaluate(`globalThis.sameTiles = (() => {
        const svg = document.querySelector('svg'), original = [...svg.querySelectorAll('*')];
        return () => {
          const current = svg.querySelectorAll('*');
          return current.length === original.length && original.every((node, i) => node === current[i]);
        };
      })()`);
      async function pixels(origin, spacing, viewportWidth) {
        await evaluate('new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(()=>done(true))))');
        const rect = await evaluate("document.querySelector('svg').getBoundingClientRect().toJSON()");
        expect(rect.width).toBe(viewportWidth);
        const image = await call('Page.captureScreenshot', {
          format: 'png', clip: {x: rect.x, y: rect.y, width: 120, height: 48, scale: 1},
        });
        const {data, width} = decodePng(Buffer.from(image.data, 'base64'));
        function stripe(x, y) {
          return [1, 2, 3].flatMap(n => [0, 4].map(delta => data[4 * (width * y + x + n * spacing + delta)] > 200));
        }
        const marks = [true, false, true, false, true, false];
        expect(stripe(origin + 3, origin + 3), mode + ' dots').toEqual(marks);
        expect(stripe(origin, 35), mode + ' ruler').toEqual(marks);
        expect(stripe(origin, 43), mode + ' row').toEqual(marks);
        expect(await evaluate('sameTiles()')).toBe(true);
      }
      await pixels(0, 18, 480);
      await click('pan');
      await pixels(3, 18, 480);
      await click('zoom');
      await pixels(3, 24, 480);
      await resize(320);
      await pixels(3, 24, 320);
      await click('back');
      await pixels(-3, 24, 320);
    } finally {
      await browser.cdp.send('Target.closeTarget', {targetId});
    }
  }
}, 120000);
