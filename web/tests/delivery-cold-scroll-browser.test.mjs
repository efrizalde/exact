import {afterAll, beforeAll, expect, test} from 'bun:test';
import {createHash} from 'node:crypto';
import {mkdtempSync, readdirSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {brotliCompressSync, constants, inflateSync} from 'node:zlib';
import {suiteBrowser} from '../../tools/browser/launch.mjs';

const savedTop = 320;
const holdFrames = 6;
const engines = process.env.EXACT_COLD_SCROLL_BROWSER?.split(',') ??
  ['chromium', 'firefox', ...(process.platform === 'darwin' ? ['webkit'] : [])];
const options = {
  chromium: {args:['--disable-back-forward-cache']},
  firefox: {firefoxUserPrefs:{'browser.sessionhistory.max_total_viewers':0}},
  webkit: {},
};
let output, temp;
beforeAll(async () => {
  output = process.env.EXACT_COLD_SCROLL_OUTPUT ?? (temp = mkdtempSync(join(tmpdir(), 'cold-scroll-')));
  if (!temp) return;
  const publish = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'delivery-cold-scroll'], {
    env:{...process.env, CARGO_INCREMENTAL:'0', EXACT_COLD_SCROLL_OUTPUT:output},
    stdout:'inherit', stderr:'inherit',
  });
  expect(await publish.exited).toBe(0);
}, 240000);
afterAll(() => { if (temp) rmSync(temp, {recursive:true, force:true}); });

function witness({target, hold}) {
  const port = () => document.querySelector('[data-testid=scroll-port]');
  const node = () => target === 'pane' ? port() : document.scrollingElement;
  const button = () => document.querySelector('[data-testid=mark]');
  const entry = navigation.currentEntry;
  const result = self.scrollWitness = {id:crypto.randomUUID(), key:entry?.key, opening:entry?.getState(),
    shows:[], frames:[], loads:0,
    // Region chunks load as modules, so the page's resource entries count them.
    get transfers() {
      return performance.getEntriesByType('resource').map(entry => new URL(entry.name))
        .filter(url => url.origin === location.origin && url.pathname.startsWith('/regions/')).map(url => url.pathname);
    }};
  addEventListener('pageshow', e => result.shows.push(e.persisted));
  // WebKit has no cache switch here. Check the response and document identity on return.
  addEventListener('unload', () => {});
  const fetchReply = fetch.bind(self);
  self.fetch = (url, ...args) => {
    const source = new URL(url, location.href);
    if (source.hostname !== 'delivery.example') return fetchReply(url, ...args);
    result.loads++;
    return fetchReply('/reply' + source.pathname, ...args);
  };
  const nativeFrame = requestAnimationFrame.bind(self);
  const sample = time => {
    const portNode = port();
    const scroller = node();
    if (!portNode?.getClientRects().length || !scroller || document.visibilityState !== 'visible') return;
    const values = [time, scroller.scrollTop, !!button()?.onclick];
    if (result.frames.at(-1)?.[0] === time) result.frames.splice(-1, 1, values);
    else result.frames.push(values);
  };
  // Observe after the route's frame callbacks as well as before them. The
  // last reading for each rendering opportunity is the one the page presents.
  self.requestAnimationFrame = callback => nativeFrame(time => { callback(time); sample(time); });
  function frame(time) {
    sample(time);
    nativeFrame(frame);
  }
  nativeFrame(frame);
  result.top = () => node().scrollTop;
  result.move = top => node().scrollTo({top, behavior:'instant'});
  result.point = () => {
    const {left, top} = port().getBoundingClientRect();
    return {x:Math.ceil(left) + 8, y:Math.ceil(top) + 8, width:1, height:1};
  };
  if (hold && sessionStorage.getItem('scroll-return')) {
    const timer = setTimeout.bind(self);
    self.setTimeout = (run, delay, ...args) => {
      if (run?.name === 'open' && !delay && !result.resume) {
        result.resume = () => timer(run, delay, ...args);
        return;
      }
      return timer(run, delay, ...args);
    };
  }
}

function readPublication(target, shape) {
  const publication = {static:'inline', 'region-static':'region-full'}[shape] ?? shape;
  return readFileSync(join(output, target, publication, 'index.html'), 'utf8');
}

async function runCase(browser, {target, shape, move, hold = false, screenshot = false, mutate, asset, stream, turn}) {
  const regional = shape.startsWith('region-');
  const staticPage = shape.endsWith('static');
  const split = shape === 'region-deferred';
  let html = readPublication(target, shape);
  const press = split && '/' + html.match(/const regionPress="(regions\/[^"]+)";/)[1];
  if (staticPage) html = html.replaceAll(/<script\b[^>]*>[\s\S]*?<\/script>/g, '');
  let sendTail, documents = 0;
  const server = Bun.serve({hostname:'127.0.0.1', port:0, fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === '/reply/inventory') return Response.json({rows:[{id:0,label:'Settled'}]});
    if (split && path.startsWith('/regions/')) {
      const file = path === asset?.path ? asset.body : Bun.file(join(output, target, shape, path));
      return new Response(file, {headers:{'content-type':'text/javascript'}});
    }
    if (path === '/') documents++;
    const returning = request.headers.get('cookie')?.includes('scroll-return=1');
    const body = mutate && returning ? mutate(html) : html;
    const headers = {'content-type':'text/html', 'cache-control':'no-store'};
    if (!stream || !returning) return new Response(body, {headers});
    const blue = /<div data-k="n\d+" style="height:900px;flex-shrink:0;background-color:#0000ffff;">/g;
    const anchor = stream === 'partial-pane' ? [...body.matchAll(blue)].map(match => match[0]) : ['<script>(()=>{'];
    expect(anchor).toHaveLength(1);
    const first = body.indexOf(anchor[0]);
    expect(first).toBeGreaterThan(0);
    expect(body.indexOf(anchor[0], first + 1)).toBe(-1);
    const bytes = new TextEncoder();
    return new Response(new ReadableStream({
      start(controller) {
        controller.enqueue(bytes.encode(body.slice(0, first)));
        sendTail = () => {
          controller.enqueue(bytes.encode(body.slice(first)));
          controller.close();
        };
      },
    }), {headers});

  }});
  const outside = Bun.serve({hostname:'127.0.0.1', port:0, fetch:() =>
    new Response('<title>Outside</title><p>Outside</p>', {headers:{'content-type':'text/html'}}),
  });
  const context = await browser.newContext({viewport:{width:500,height:500}});
  const page = await context.newPage();
  page.setDefaultTimeout(7000);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  const waitForPress = () => page.waitForFunction(path => scrollWitness.transfers.includes(path), press);
  async function warmRegion() {
    const id = await page.evaluate(() => scrollWitness.id);
    // Follow the anchor without scrolling it into the document viewport.
    await page.getByTestId('open').evaluate(link => link.click());
    await page.waitForURL('**/items/one');
    await page.getByTestId('item').waitFor();
    await page.goBack({waitUntil:'commit'});
    await page.getByTestId('open').waitFor();
    expect(await page.evaluate(() => scrollWitness.id)).toBe(id);
    await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
  }
  try {
    await page.addInitScript(witness, {target, hold});
    await page.goto(server.url.href);
    if (split) await waitForPress();
    if (!staticPage) {
      if (regional) await warmRegion();
      else await page.waitForSelector('[data-testid=row-0]');
    }
    const departure = await page.evaluate(({top, staticPane}) => {
      const w = scrollWitness;
      w.move(top);
      if (w.top() !== top) throw Error('The fixture cannot reach the saved position');
      // Exercise browser entry storage on markup with no application script.
      if (staticPane) navigation.updateCurrentEntry({state:{scroll:{nodes:[[[], 0, top]]}}});
      navigation.addEventListener('navigate', () => {
        sessionStorage.setItem('scroll-departure', JSON.stringify(navigation.currentEntry.getState()?.scroll ?? null));
      }, {once:true});
      sessionStorage.setItem('scroll-return', '1');
      document.cookie = 'scroll-return=1; Path=/';
      return {id:w.id, key:navigation.currentEntry.key};
    }, {top:savedTop, staticPane:staticPage && target === 'pane'});
    if (move === 'reload') {
      await Promise.all([page.waitForNavigation({waitUntil:'commit'}), page.evaluate(() => { setTimeout(() => location.reload(), 0); })]);
    } else {
      await Promise.all([
        page.waitForURL(outside.url.href),
        page.evaluate(url => { setTimeout(() => location.assign(url), 0); }, outside.url.href),
      ]);
      await page.goBack({waitUntil:'commit'});
    }
    if (stream) {
      await page.waitForFunction(n => scrollWitness.frames.length >= n, holdFrames);
      sendTail();
    }
    let pixel;
    if (hold) {
      await page.waitForFunction(n => !!scrollWitness.resume && scrollWitness.frames.length >= n, holdFrames);
      expect(await page.evaluate(n => scrollWitness.frames.slice(0, n).every(([, , active]) => !active), holdFrames)).toBe(true);
      if (screenshot) pixel = firstPixel(await page.screenshot({
        clip:await page.evaluate(() => scrollWitness.point()),
      }));
      await page.evaluate(() => { scrollWitness.resume(); });
    }
    if (!regional && !staticPage) await page.waitForSelector('[data-testid=row-0]');
    await page.waitForFunction(() => scrollWitness.shows.length === 1);
    if (split) await waitForPress();
    const reading = await page.evaluate(() => new Promise(resolve => {
      requestAnimationFrame(() => requestAnimationFrame(() => requestAnimationFrame(() => {
        const w = scrollWitness;
        const offsets = state => state?.scroll?.nodes.map(([, , top]) => top) ?? null;
        resolve({id:w.id, key:w.key, shows:w.shows, frames:w.frames, settled:w.top(), loads:w.loads, transfers:w.transfers,
          entryOffsets:[offsets(w.opening), offsets(navigation.currentEntry.getState())],
          type:performance.getEntriesByType('navigation')[0].type,
          departure:offsets({scroll:JSON.parse(sessionStorage.getItem('scroll-departure'))}),
          fcp:performance.getEntriesByName('first-contentful-paint')[0]?.startTime ?? null});
      })));
    }));
    expect(errors).toEqual([]);
    expect(documents, 'the server delivers both documents').toBe(2);
    expect(reading.id).not.toBe(departure.id);
    expect(reading.key).toBe(departure.key);
    expect(reading.shows).toEqual([false]);
    expect(reading.type).toBe(move === 'reload' ? 'reload' : 'back_forward');
    expect(reading.loads).toBe(regional || staticPage ? 0 : 1);
    expect(reading.transfers, 'only the press listener loads before navigation').toEqual(split ? [press] : []);
    expect(reading.frames.length).toBeGreaterThanOrEqual(2);
    if (target === 'pane') expect(reading.departure, 'departure stored a declared offset').toEqual([savedTop]);
    if (screenshot && !hold) pixel = firstPixel(await page.screenshot({
      clip:await page.evaluate(() => scrollWitness.point()),
    }));
    if (turn) {
      await page.getByTestId('mark').click();
      expect(await page.getByTestId('marked').textContent()).toBe('1');
      expect(await page.evaluate(() => scrollWitness.top()), 'a live turn keeps the settled pane').toBe(reading.settled);
      expect(errors).toEqual([]);
    }
    let continued;
    if (split) {
      await warmRegion();
      const after = await page.evaluate(() => ({top:scrollWitness.top(), transfers:scrollWitness.transfers}));
      const requests = after.transfers.slice(reading.transfers.length);
      expect(requests, 'the first link requests two templates and the continuation').toHaveLength(3);
      expect(new Set(after.transfers).size).toBe(4);
      continued = after.top;
      expect(errors).toEqual([]);
    }
    const {frames, settled, fcp, entryOffsets} = reading;
    return {
      first:frames[0][1], settled, wrong:frames.filter(([, top]) => top !== savedTop).length,
      cold:frames.filter(([, , active]) => !active).map(([, top]) => top),
      fcp, pixel, continued, entryOffsets, frames:frames.map(([time, top, active]) => [Math.round(time), top, active]),
    };
  } finally {
    try { await context.close(); } finally { server.stop(true); outside.stop(true); }
  }
}

// The first pixel of the first PNG row has no filter neighbours.
function firstPixel(png) {
  expect(png.readUInt32BE(16)).toBe(1);
  expect(png.readUInt32BE(20)).toBe(1);
  expect(png[24]).toBe(8);
  expect([2, 6]).toContain(png[25]);
  const chunks = [];
  for (let at = 8; at < png.length;) {
    const bytes = png.readUInt32BE(at);
    if (png.toString('ascii', at + 4, at + 8) === 'IDAT') chunks.push(png.subarray(at + 8, at + 8 + bytes));
    at += bytes + 12;
  }
  return [...inflateSync(Buffer.concat(chunks)).subarray(1, 4)];
}

function at(html, anchor, addition) {
  expect(html.split(anchor).length - 1, anchor).toBe(1);
  return html.replace(anchor, () => addition);
}

const readScroll = "{const s=navigation.currentEntry.getState();if(s?.scope?.startsWith(scopeKey))for(const [p,x,y]of s.scroll?.nodes||[]){const n=routeNode(p);if(routeVisible(n)){n.scrollLeft=x;n.scrollTop=y;}}}";
const schedule = 'if(!startupBoundary(activate))activate();';
const adopt = 'function activate(){try{if(routeOpen())return;';
function scopeKey(script) {
  const scope = [...script.matchAll(/const scopeKey=("[0-9a-f]{16}");/g)];
  expect(scope).toHaveLength(1);
  return scope[0][1];
}

function headPrelude(html, scope = scopeKey(html)) {
  const reader = `<script>{const s=navigation.currentEntry.getState(),nodes=s?.scope?.startsWith(${scope})&&s.scroll?.nodes.slice();if(nodes?.length){const o=new MutationObserver(()=>{for(let i=nodes.length;i--;){const [p,x,y]=nodes[i],n=document.querySelector(p.map(k=>'[data-k="'+CSS.escape(k)+'"]').join('>'));if(n?.getClientRects().length){n.scrollLeft=x;n.scrollTop=y;if(n.scrollLeft===x&&n.scrollTop===y)nodes.splice(i,1);}}if(!nodes.length)o.disconnect();});o.observe(document,{childList:true,subtree:true});addEventListener('DOMContentLoaded',()=>o.disconnect(),{once:true});}}</script>`;
  return at(html, '</head>', reader + '</head>');
}

const trials = {
  prelude: html => at(html, schedule, readScroll + schedule),
  headPrelude,
  task: html => at(html, adopt, adopt + readScroll),
  session: html => html,
};

function regionTrials() {
  const beforeCapture = 'published=nav;routeCapture();patch(r,source);stamp();';
  const dir = join(output, 'pane', 'region-deferred', 'regions');
  const matches = readdirSync(dir).map(name => ({
    path:'/regions/' + name, body:readFileSync(join(dir, name), 'utf8'),
  })).filter(({body}) => body.includes(beforeCapture));
  expect(matches).toHaveLength(1);
  const [kernel] = matches;
  const scope = scopeKey(kernel.body);
  const reader = `{const s=navigation.currentEntry.getState();if(s?.scope?.startsWith(${scope}))for(const [p,x,y]of s.scroll?.nodes||[]){let n=r;for(const k of p)n=Array.from(n?.children||[]).find(c=>c.dataset.k===k);if(n&&!n.closest('[inert],[hidden]')){n.scrollLeft=x;n.scrollTop=y;}}}`;
  const root = [
    'const r=document.currentScript.parentElement,regionState={slots:[]};',
    'const r=document.currentScript.parentElement;',
  ];
  function cold(html) {
    const sites = root.filter(anchor => html.includes(anchor));
    expect(sites).toHaveLength(1);
    return at(html, sites[0], sites[0] + reader);
  }
  function continuation(js) {
    const body = at(kernel.body, beforeCapture, js + beforeCapture);
    const path = '/regions/' + createHash('sha256').update(body).digest('base64url') + '.js';
    return {mutate: html => at(html, kernel.path, path), asset:{path, body}};
  }
  return {
    baseline:{mutate: html => html},
    prelude:{mutate:cold},
    headPrelude:{mutate: html => headPrelude(html, scope)},
    task:continuation(readScroll),
    session:continuation('if(current().scroll)routeScrollRestore(true,true);'),
    kernel,
  };
}

function size(html) {
  const bytes = Buffer.from(html);
  return [bytes.length, brotliCompressSync(bytes, {params:{
    [constants.BROTLI_PARAM_QUALITY]:11, [constants.BROTLI_PARAM_LGWIN]:22,
  }}).length];
}

function assertSettled(row, top = savedTop) {
  expect(row.settled, 'the pane settles at its opening offset').toBe(top);
}

function assertFirstFrame(row, top) {
  expect(row.first, 'the first rendered frame has the expected offset').toBe(top);
}

function nativeOffset(target, engine, control) {
  if (target === 'window') return savedTop;
  if (engine !== 'firefox') return 0;
  // Firefox can restore an element in static markup. Compare with the same engine and traversal.
  expect([0, savedTop]).toContain(control.first);
  return control.first;
}

function assertEntryOffsets(rows, retained) {
  const offsets = retained ? [savedTop] : null;
  for (const [shape, row] of Object.entries(rows)) {
    expect(row.entryOffsets, `${shape} entry offset at document start and after settling`).toEqual([offsets, offsets]);
  }
}

for (const engine of engines) {
  test(`${engine} cold scrollbar positions on reload and uncached Back`, async () => {
    const browser = await suiteBrowser(engine, options[engine]);
    try {
      if (process.env.EXACT_COLD_SCROLL_TRIAL) {
        const html = readPublication('pane', 'deferred');
        const baseline = size(html);
        for (const [trial, mutate] of Object.entries(trials)) for (const move of ['reload', 'back']) {
          const bytes = size(mutate(html)).map((n, i) => n - baseline[i]);
          const held = await runCase(browser, {target:'pane', move, shape:'deferred', hold:true, mutate});
          const streamed = await runCase(browser, {target:'pane', move, shape:'deferred', stream:true, mutate});
          const partial = trial === 'headPrelude'
            ? await runCase(browser, {target:'pane', move, shape:'deferred', stream:'partial-pane', mutate})
            : undefined;
          console.log('COLD_SCROLL_PRICE', JSON.stringify({engine, trial, move, bytes, held, streamed, partial}));
        }
        return;
      }
      for (const target of ['pane', 'window']) for (const move of ['reload', 'back']) {
        const rows = {};
        for (const shape of ['inline', 'deferred', 'static']) {
          rows[shape] = await runCase(browser, {target, move, shape, turn:target === 'pane' && shape !== 'static'});
        }
        const pair = ({first, settled}) => [first, settled];
        const native = nativeOffset(target, engine, rows.static);
        const retained = engine !== 'webkit' || move !== 'back';
        const adopted = retained ? savedTop : native;
        assertFirstFrame(rows.static, native);
        assertSettled(rows.static, native);
        assertFirstFrame(rows.inline, adopted);
        assertSettled(rows.inline, adopted);
        assertFirstFrame(rows.deferred, rows.deferred.frames[0][2] ? adopted : native);
        assertSettled(rows.deferred, adopted);
        if (target === 'pane') {
          rows.held = await runCase(browser, {target, move, shape:'deferred', hold:true, screenshot:true});
          assertFirstFrame(rows.held, native);
          assertSettled(rows.held, adopted);
          expect(rows.held.cold.every(top => top === native)).toBe(true);
          expect(rows.held.pixel).toEqual(native === 0 ? [255, 0, 0] : [0, 0, 255]);
          assertEntryOffsets(rows, retained);
        }
        console.log('COLD_SCROLL', JSON.stringify({engine, target, move,
          ...Object.fromEntries(Object.entries(rows).map(([shape, row]) => [shape, pair(row)])),
          heldFrames:rows.held?.cold.length, heldPixel:rows.held?.pixel, firstPaint:rows.held?.fcp}));
      }
    } finally {
      await browser.close();
    }
  }, 90000);

  test(`${engine} split regions reopen the saved browser entry`, async () => {
    const browser = await suiteBrowser(engine, options[engine]);
    try {
      if (process.env.EXACT_COLD_SCROLL_TRIAL) {
        const {kernel, ...variants} = regionTrials();
        const source = size(kernel.body);
        for (const [trial, options] of Object.entries(variants)) {
          const prices = ['index.html', 'routes/1.html'].map(file => {
            const html = readFileSync(join(output, 'pane', 'region-deferred', file), 'utf8');
            const base = size(html);
            return [file, size(options.mutate(html)).map((n, i) => n - base[i])];
          });
          const chunk = options.asset ? size(options.asset.body).map((n, i) => n - source[i]) : [0, 0];
          for (const move of ['reload', 'back']) {
            const args = {target:'pane', shape:'region-deferred', move, ...options};
            const normal = await runCase(browser, args);
            const streamed = await runCase(browser, {...args, stream:true});
            const partial = trial === 'headPrelude' ? await runCase(browser, {...args, stream:'partial-pane'}) : undefined;
            console.log('COLD_SCROLL_REGION_PRICE', JSON.stringify({engine, move, trial, prices, chunk, normal, streamed, partial}));
          }
        }
        return;
      }
      for (const target of ['pane', 'window']) for (const move of ['reload', 'back']) {
        const rows = {};
        for (const shape of ['region-full', 'region-deferred', 'region-static']) {
          rows[shape] = await runCase(browser, {target, move, shape, screenshot:target === 'pane' && shape === 'region-deferred'});
        }
        const full = rows['region-full'], cold = rows['region-deferred'], alone = rows['region-static'];
        const native = nativeOffset(target, engine, alone);
        const retained = engine !== 'webkit' || move !== 'back';
        const adopted = retained ? savedTop : native;
        assertFirstFrame(full, adopted);
        assertSettled(full, adopted);
        for (const row of [cold, alone]) {
          assertFirstFrame(row, native);
          assertSettled(row, native);
        }
        if (target === 'pane') {
          expect(cold.pixel).toEqual(native === 0 ? [255, 0, 0] : [0, 0, 255]);
          expect(cold.continued).toBe(native);
          assertEntryOffsets(rows, retained);
        }
        console.log('COLD_SCROLL_REGION', JSON.stringify({engine, target, move,
          ...Object.fromEntries(Object.entries(rows).map(([shape, row]) => [shape, [row.first, row.settled]])),
          continued:rows['region-deferred'].continued, pixel:rows['region-deferred'].pixel,
        }));
      }
    } finally {
      await browser.close();
    }
  }, 90000);
}

if (engines.includes('chromium') && !process.env.EXACT_COLD_SCROLL_TRIAL) {
  test('chromium the settled-offset check refuses a skipped opening restore', async () => {
    const browser = await suiteBrowser('chromium', options.chromium);
    try {
      const mutate = html => at(html,
        'if(startupScroll!==undefined&&(!current().scroll||startupScroll))return;',
        'if(startupScroll!==undefined)return;');
      const row = await runCase(browser, {target:'pane', move:'reload', shape:'deferred', hold:true, mutate});
      expect(() => assertSettled(row)).toThrow('the pane settles at its opening offset');
      expect([row.first, row.settled]).toEqual([0, 0]);
      console.log('COLD_SCROLL_SEED opening restore suppressed; settled at 0');
    } finally {
      await browser.close();
    }
  }, 30000);
}
