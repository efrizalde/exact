import {controlAppearance} from './support/control-appearance.mjs';
import { afterAll, beforeAll, expect, test } from 'bun:test';
import { existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { decodePng } from '../../tools/browser/png.mjs';
import { suiteBrowser } from '../../tools/browser/launch.mjs';
import { tool } from '../../tools/browser/paths.mjs';
import { fixtureReady } from './support/browser.mjs';
import { once } from './support/differential.mjs';

import { intrinsicWidths, tooltipContent, tooltipFixture } from './support/tooltip-content.mjs';
import { dialogHints, followingHints, pointerHints, pointerPolicies, shortcutHints } from './support/shortcut-hints.mjs';
import { componentPercent, functionIcons } from './support/component-values.mjs';
import { registerPublications } from './support/publications.mjs';
import { appShortcuts } from './support/app-shortcuts.mjs';

for (const engine of ['chromium','firefox']) for (const dev of [false,true]) {
  test(`the app routes unclaimed shortcuts in ${engine} (dev=${dev})`, async () => {
    const host = engine === 'chromium' ? browser : await suiteBrowser(engine);
    try {
      await appShortcuts(build, (html, run) => visit(html, run, undefined, host), engine, dev);
    } finally {
      if (host !== browser) await host.close();
    }
  });
}

const root = resolve(import.meta.dir, '../..');
const cli = process.env.EXACT_LIST_MAXIMUM_CLI ?? tool(root, 'exact', ['-p', 'exact-cli', '--bin', 'exact']);
const replies = `type Row = { id: number }
source load() -> Row[2]:
  url "https://bounds.example/rows"
source post() -> number[2]:
  url "https://bounds.example/save"
  method "POST"
component App:
  resource rows = load() as shape Row[2] else empty()
  mutation saved as shape number[2]
  action save:
    send saved = post()
  view:
    column:
      text rows.length.toString() testId="rows"
      text (match failure(rows) { case some(why) => why.code, case none => "ok" }) testId="resource"
      text pending(saved).toString() testId="pending"
      text (match failure(saved) { case some(why) => why.message, case none => "" }) testId="mutation-message"
      text (match failure(saved) { case some(why) => why.code, case none => "ok" }) testId="mutation"
      text (match saved { case some(value) => value.length.toString(), case none => "none" }) testId="saved"
      button press=save testId="save":
        text "Save"
`;
const state = `routes nav:
  home "/"
  notfound render=build
component App:
  state before = "initial"
  state tags: string[2] = ["initial"]
  action submit:
    before = before
  action edit(value: string):
    before = value
  action capture:
    before = "changed"
    tags = searchParam(top(nav), "tags").split(",")
  view:
    column:
      input value=before input=edit submit=submit aria-label="Before" testId="edit"
      text before testId="before"
      text tags.join(",") testId="tags"
      text "restore(saved.slots); visitRecord() function array(v)" testId="literal"
      button press=capture testId="capture":
        text "Capture"
`;
function ownedVisit(source) {
  const routed = once(source, '  home "/"', '  tab home "/"');
  const view = once(routed, 'component App:\n', `component App:
  view:
    column:
      for tab in nav.tabs key=tab.name:
        for visit in tab.stack key=visit.id:
          column navigationKey=\`\${visit.id}\`:
            Visit(query=searchParam(top(nav), "tags"))
component Visit:
  props:
    query: string
`);
  return once(view, 'tags = searchParam(top(nav), "tags").split(",")', 'tags = query.split(",")');
}
let browser, work;
beforeAll(async () => {
  work = mkdtempSync(join(tmpdir(), 'exact-list-maximum-'));
  browser = await suiteBrowser('chromium');
});
afterAll(async () => {
  await browser?.close();
  if (work) rmSync(work, { recursive: true, force: true });
});

function build(name, source, dev, inputs = {}) {
  const app = join(work, name);
  mkdirSync(app);
  writeFileSync(join(app, 'app.json'), '{"name":"Bounds","app":{"id":"dev.exact.bounds","name":"Bounds"}}');
  writeFileSync(join(app, 'app.contract'), source);
  for (const [file, bytes] of Object.entries(inputs)) {
    const path = join(app, file);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, bytes);
  }
  const out = join(app, 'out');
  const result = Bun.spawnSync([cli, '--static-web', 'build', app, '--out', out, '--json', ...(dev ? ['--dev'] : [])], { cwd: root });
  return { result, out };
}

function publish(name, source, dev) {
  const { result, out } = build(name, source, dev);
  expect(result.exitCode, result.stdout.toString() + result.stderr.toString()).toBe(0);
  return readFileSync(join(out, 'index.html'), 'utf8');
}

async function visit(html, run, answer, host = browser) {
  let content, page;
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0,
    fetch: request => answer?.(new URL(request.url).pathname)
      ?? new Response(content, { headers: { 'content-type': 'text/html' } }),
  });
  try {
    content = typeof html === 'function' ? html(server.url.origin) : html;
    page = await host.newPage();
    await run(page, server.url);
  }
  finally {
    await page?.context().close();
    server.stop(true);
  }
}

for (const dev of [false, true]) {
  test(`one publication uses its serving origin for typed reads and writes (dev=${dev})`, async () => {
    const html = publish(`serving-origin-${dev}`, `type Reply = { at: number }
source load(id: string) -> Reply:
  origin serving
  url "/api/look/{id}"
source save(id: string) -> Reply:
  origin serving
  url "/api/look/{id}"
  method "PUT"
  body json
component App:
  resource row = load("a/b") as shape Reply else empty(at=0)
  mutation saved as shape Reply
  action store:
    send saved = save("a/b")
  view:
    column:
      text row.at.toString() testId="row"
      text (match saved { case some(v) => v.at.toString(), case none => "idle" }) testId="saved"
      text (match failure(saved) { case some(why) => why.code, case none => "" }) testId="failure"
      button "Store" press=store
`, dev);
    const elsewhere = [];
    const other = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      elsewhere.push(new URL(request.url).pathname);
      return Response.json({ at: 999 });
    } });
    const document = html.replace('<head>', `<head><base href="${other.url.href}">`);
    const servers = [];
    try {
      for (const at of [1, 2]) {
        const requests = [];
        let reply = 'valid';
        const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
          const path = new URL(request.url).pathname;
          if (path === '/') return new Response(document, { headers: { 'Content-Type': 'text/html' } });
          if (!path.startsWith('/api/')) return new Response(null, { status: 404 });
          requests.push([request.method, path, request.headers.get('cookie'), await request.text()]);
          if (reply === 'redirect') return Response.redirect(new URL('/redirect', other.url), 307);
          return Response.json({ at: reply === 'invalid' ? 'wrong shape' : at });
        } });
        servers.push(server);
        const page = await browser.newPage();
        try {
          await page.context().addCookies([{ name: 'session', value: 'local', url: server.url.href }]);
          await page.goto(server.url.href);
          const wait = (id, value) => page.waitForFunction(([id, value]) =>
            window.document.querySelector('[data-testid="' + id + '"]')?.textContent === value, [id, value], { timeout: 4000 });
          await wait('row', String(at));
          const store = page.getByRole('button', { name: 'Store' });
          await store.click();
          await wait('saved', String(at));
          expect(requests).toEqual([['GET', '/api/look/a%2Fb', null, ''], ['PUT', '/api/look/a%2Fb', null, '{"id":"a/b"}']]);
          reply = 'invalid';
          await store.click();
          await wait('failure', 'shape');
          reply = 'redirect';
          await store.click();
          await page.waitForFunction(() => {
            const code = window.document.querySelector('[data-testid="failure"]')?.textContent;
            return code && code !== 'shape';
          }, undefined, { timeout: 4000 });
          expect(requests.length).toBe(4);
        } finally {
          await page.context().close();
        }
      }
      expect(elsewhere.filter(path => path === '/redirect' || path.startsWith('/api/'))).toEqual([]);
    } finally {
      for (const server of servers) server.stop(true);
      other.stop(true);
    }
  }, 30000);
}

const read = (page, id) => page.getByTestId(id).textContent();

registerPublications(build, visit, read, cli);
for (const engine of ['chromium', 'firefox']) {
  test(`a native color well fills its cell and keeps keyboard focus in ${engine}`, async () => {
    const html = publish(`color-well-${engine}`, `component App:
  view:
    column:
      input type="color" value="#235dac" aria-label="Tint" width=26 height=26 appearance="none" padding=0 border-width=0:
        ::color-swatch:
          border-width=0
          border-radius=0
      input type="color" disabled=true aria-label="Locked"
      button "Next"
`, false);
    const host = await suiteBrowser(engine);
    const page = await host.newPage({ deviceScaleFactor: 1 });
    try {
      await page.setContent(html);
      const field = page.getByLabel('Tint');
      const { width, height, data } = decodePng(await field.screenshot());
      expect([width, height]).toEqual([26, 26]);
      for (const [x, y] of [[1, 1], [24, 1], [13, 13], [1, 24], [24, 24]]) {
        const offset = (y * width + x) * 4;
        expect(Array.from(data.subarray(offset, offset + 4))).toEqual([35, 93, 172, 255]);
      }
      await page.keyboard.press('Tab');
      expect(await field.evaluate(n => n.type === 'color' && n.matches(':focus-visible'))).toBe(true);
      await page.keyboard.press('Tab');
      expect(await page.getByRole('button').evaluate(n => n === document.activeElement)).toBe(true);
      expect(await page.getByLabel('Locked').isDisabled()).toBe(true);
    } finally {
      await page.context().close();
      await host.close();
    }
  });
}
for (const engine of ['chromium', 'firefox']) for (const dev of [false,true]) {
  test(`selection and scrollbar colors stay inside their editor in ${engine} (${dev ? 'development' : 'release'})`, async () => {
    const {result, out} = build(`editor-colors-${engine}-${dev}`, `component App:
  state label = "first"
  action rename:
    label = "second"
  view:
    column:
      view overflow="auto" height=40 scrollbar-width="thin" scrollbar-color="rail.ink transparent" data-label=label testId="editor":
        ::selection:
          color="#ffffff"
          background-color="selection.ink"
        text "Select me" testId="text"
        input aria-label="Editable" value="Edit me"
        view height=280:
          ::selection:
            background-color="#991122"
          text "Nested" testId="nested"
      view -exact-mode="tone=warm" testId="pin":
        ::selection:
          background-color="selection.ink"
        text "Pinned" testId="pinned"
      view overflow="auto" height=40 scrollbar-width="thin" testId="plain":
        view height=280
      text "Outside" testId="outside"
      button "Rename" press=rename
`, dev, {'app.json':JSON.stringify({name:'Editor',app:{id:'dev.exact.editor',name:'Editor'},data:['label']}), 'app.forma': `forma editor

axes
  tone = cool | warm

theme
  rail.ink = #667788
  selection.ink = #225577
    when tone=warm: #993311
`});
    expect(result.exitCode, result.stdout.toString()).toBe(0);
    const html = readFileSync(join(out, 'index.html'), 'utf8');
    const server = Bun.serve({hostname:'127.0.0.1',port:0,fetch:()=>new Response(html,{headers:{'content-type':'text/html'}})});
    const page = await (await suiteBrowser(engine)).newPage();
    try {
      await page.goto(server.url.href);
      const editor = page.getByTestId('editor');
      const text = page.getByTestId('text');
      const field = page.getByLabel('Editable');
      const outside = page.getByTestId('outside');
      const selection = el => el.evaluate(node => {
        const style = getComputedStyle(node, '::selection');
        return [style.color, style.backgroundColor];
      });
      const colors = ['rgb(255, 255, 255)', 'rgb(34, 85, 119)'];
      const normal = await text.evaluate(node => [getComputedStyle(node).color, getComputedStyle(node).caretColor]);
      await text.evaluate(node => {
        const range = document.createRange();
        range.selectNodeContents(node);
        getSelection().removeAllRanges();
        getSelection().addRange(range);
      });
      expect(await page.evaluate(() => getSelection().toString())).toBe('Select me');
      expect(await selection(text)).toEqual(colors);
      expect(await selection(outside)).not.toEqual(colors);
      expect((await selection(page.getByTestId('pinned')))[1]).toBe('rgb(153, 51, 17)');
      expect(await selection(page.getByTestId('nested'))).toEqual([colors[0], 'rgb(153, 17, 34)']);
      expect(await text.evaluate(node => [getComputedStyle(node).color, getComputedStyle(node).caretColor])).toEqual(normal);
      await field.evaluate(node => { node.focus(); node.setSelectionRange(0, 4); });
      expect(await field.evaluate(node => node.value.slice(node.selectionStart, node.selectionEnd))).toBe('Edit');
      expect(await selection(field)).toEqual(colors);
      expect(await editor.evaluate(node => getComputedStyle(node).scrollbarColor)).toBe('rgb(102, 119, 136) rgba(0, 0, 0, 0)');
      expect(html).toContain('scrollbar-width:thin');
      expect(await editor.evaluate(node => getComputedStyle(node).scrollbarWidth)).toBe(await page.getByTestId('plain').evaluate(node => getComputedStyle(node).scrollbarWidth));
      expect(await outside.evaluate(node => getComputedStyle(node).scrollbarColor)).toBe('auto');
      expect(await editor.evaluate(node => { node.scrollTop = 20; return node.scrollTop; })).toBe(20);
      await page.getByRole('button', {name:'Rename'}).click();
      expect(await editor.getAttribute('data-label')).toBe('second');
      expect(await selection(field)).toEqual(colors);
      await page.emulateMedia({forcedColors:'active'});
      expect(await editor.evaluate(node => getComputedStyle(node).scrollbarColor)).toBe('auto');
      expect(await selection(text)).not.toEqual(colors);
    } finally {
      await page.close();
      server.stop(true);
    }
  });

  test(`a keyed native range paints the shared value in ${engine} (${dev ? 'development' : 'release'})`, async () => {
    const html = publish(`slider-${engine}-${dev}`, `component App:
  state gain = 4.25
  action edit(value: number):
    gain = value
  action amount(value: string):
    gain = match parseNumber(value) { case some(v) => v, case none => gain }
  action reset:
    gain = 8
  view:
    column:
      for row in [1] key=row:
        input type="range" min="0" max="10" step="0.25" value=gain input=edit aria-label="Gain" width=120 height=26:
          ::slider-track:
            height=4
            background-color="#112233"
          ::slider-fill:
            background-color="#ee2200"
          ::slider-thumb:
            width=12
            background-color="#3344ff"
            box-shadow="0 0 0 2px #00ff00"
          :hover::slider-thumb:
            box-shadow="0 0 0 4px #ff00ff"
          :active::slider-thumb:
            box-shadow="0 0 0 6px #0000ff"
      input type="number" value=gain.toString() input=amount aria-label="Amount"
      button "Reset" press=reset
      text gain.toString()
`, dev);
    const host = await suiteBrowser(engine);
    const server = Bun.serve({hostname:'127.0.0.1',port:0,fetch:()=>new Response(html,{headers:{'content-type':'text/html'}})});
    try {
      const page = await host.newPage({ deviceScaleFactor: 1, hasTouch: true });
      await page.goto(server.url.href);
      const range = page.getByLabel('Gain');
      const amount = page.getByLabel('Amount');
      async function check(value) {
        expect(await range.inputValue()).toBe(String(value));
        expect(await amount.inputValue()).toBe(String(value));
        const { width, height, data } = decodePng(await range.screenshot());
        expect([width, height]).toEqual([120, 26]);
        const center = Math.round(6 + (width - 12) * value / 10);
        const color = x => {
          const offset = (Math.floor(height / 2) * width + x) * 4;
          return Array.from(data.subarray(offset, offset + 3));
        };
        expect(color(center)).toEqual([51, 68, 255]);
        if (center > 15) expect(color(center - 14)).toEqual([238, 34, 0]);
        if (center < width - 15) expect(color(center + 14)).toEqual([17, 34, 51]);
      }
      async function halo(value, radius, rgb) {
        const {width,height,data} = decodePng(await range.screenshot());
        const x = Math.round(6 + (width - 12) * value / 10), y = Math.floor(height / 2) - radius;
        const offset = (y * width + x) * 4;
        expect(Array.from(data.subarray(offset,offset+3))).toEqual(rgb);
      }
      await check(4.25);
      await halo(4.25,7,[0,255,0]);
      await range.press('ArrowRight');
      await check(4.5);
      await range.press('End');
      await check(10);
      await halo(10,7,[0,255,0]);
      await range.press('Home');
      await check(0);
      const box = await range.boundingBox();
      await page.mouse.move(box.x + 6, box.y + box.height / 2);
      await halo(0,9,[255,0,255]);
      await page.mouse.down();
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      await halo(5,11,[0,0,255]);
      await page.mouse.up();
      await halo(5,9,[255,0,255]);
      await range.evaluate(n=>n.disabled=true);
      await halo(5,7,[0,255,0]);
      await range.evaluate(n=>n.disabled=false);
      await page.mouse.move(box.x + box.width + 5, box.y + box.height + 5);
      await check(5);
      await amount.fill('2.5');
      await check(2.5);
      await page.getByRole('button').click();
      await check(8);
      await halo(8,7,[0,255,0]);
      if (engine === 'chromium') {
        const cdp = await page.context().newCDPSession(page);
        const x = box.x + Math.round(6 + (box.width - 12) * 0.8), y = box.y + box.height / 2;
        await range.evaluate(n=>{n.addEventListener('pointercancel',()=>n.dataset.cancelled='yes',{once:true});});
        await cdp.send('Input.dispatchTouchEvent',{type:'touchStart',touchPoints:[{x,y}]});
        await cdp.send('Input.dispatchTouchEvent',{type:'touchCancel',touchPoints:[]});
        expect(await range.evaluate(n=>[n.dataset.cancelled,n.matches(':active')])).toEqual(['yes',false]);
        await cdp.detach();
      }
    } finally {
      server.stop(true);
      await host.close();
    }
  });
}
for (const engine of ['chromium', 'firefox']) for (const dev of [false, true]) {
  test(`a delayed tooltip follows the live keyed target in a scrolling modal in ${engine} (dev=${dev})`, async () => {
    const html = publish(`modal-tooltip-${engine}-${dev}`, tooltipFixture(), dev);
    const host = engine === 'chromium' ? browser : await suiteBrowser(engine);
    try {
      await visit(html, async (page, url) => {
        await page.goto(url.href);
        await page.getByRole('button', { name: 'Open' }).click();
        const row = page.getByRole('dialog').getByRole('button', { name: 'One', exact: true });
        const open = page.locator('[role=tooltip]:popover-open');
        await page.clock.install();
        await page.clock.pauseAt(new Date(Date.now() + 1000));
        const enter = () => row.evaluate(n => {
          const r = n.getBoundingClientRect();
          n.dispatchEvent(new PointerEvent('pointerover', { bubbles: true, clientX: r.left + 18 }));
        });
        await enter();
        await page.clock.runFor(200);
        await row.locator(':scope > *').first().evaluate(n => {
          n.dispatchEvent(new PointerEvent('pointerover', { bubbles: true, relatedTarget: n.parentElement }));
        });
        await page.getByRole('button', { name: 'Order' }).evaluate(n => n.click());
        await page.clock.runFor(179);
        expect(await open.count()).toBe(0);
        await page.clock.runFor(1);
        expect(await open.textContent({timeout:1000})).toBe('One');
        const rect = await row.boundingBox(), tip = await open.boundingBox();
        expect(Math.abs(tip.x + tip.width / 2 - (rect.x + 18))).toBeLessThan(2);
        expect(await open.evaluate(n => [n.closest('dialog').matches(':modal'), getComputedStyle(n).pointerEvents])).toEqual([true, 'none']);
        await page.getByTestId('scroll').dispatchEvent('scroll');
        expect(await open.count()).toBe(0);
        await page.getByRole('dialog').getByRole('button', { name: 'Two', exact: true }).focus();
        await page.keyboard.press('Tab');
        expect(await row.evaluate(n => n.matches(':focus-visible'))).toBe(true);
        await page.clock.runFor(200);
        expect(await open.count()).toBe(1);
        const centered = await open.boundingBox();
        expect(Math.abs(centered.x + centered.width / 2 - (rect.x + rect.width / 2))).toBeLessThan(2);
        await page.keyboard.press('Escape');
        expect(await open.count()).toBe(0);
        expect(await row.evaluate(n => n === document.activeElement && n.closest('dialog').open)).toBe(true);
        await enter();
        await page.clock.runFor(380);
        await row.dispatchEvent('pointerdown');
        expect(await open.count()).toBe(0);
        await enter();
        await row.dispatchEvent('pointerout');
        await page.clock.runFor(380);
        expect(await open.count()).toBe(0);
        await enter();
        await page.getByRole('button', { name: 'Remove' }).evaluate(n => n.click());
        await page.clock.runFor(380);
        expect(await open.count()).toBe(0);
        await page.getByRole('dialog').getByRole('button', { name: 'Two', exact: true }).dispatchEvent('pointerover');
        await page.keyboard.press('Escape');
        expect(await page.locator('dialog:modal').count()).toBe(0);
        await page.clock.runFor(380);
        expect(await open.count()).toBe(0);
      }, undefined, host);
    } finally {
      if (host !== browser) await host.close();
    }
  }, 15000);
}

test('tooltip drag and background policies work independently', () => pointerPolicies(build, visit));
test('opt-in tooltips follow focused controls and center small pointer targets', () => followingHints(build, visit));
for (const engine of ['chromium', 'firefox']) {
  test(`pointer movement inside a button takes over a keyboard tooltip once in ${engine}`, async () => {
    const host = engine === 'chromium' ? browser : await suiteBrowser(engine);
    try {
      await pointerHints(build, (html, run) => visit(html, run, undefined, host), engine);
    } finally {
      if (host !== browser) await host.close();
    }
  });
}
test('a dialog reopened under a still pointer keeps its keyboard tooltip on resize', () => dialogHints(build, visit));
test('a visual shortcut hint leaves focus and dialog Escape with the control', () => shortcutHints(build, visit));
test('intrinsic widths reach ordinary views and manual tooltips', () => intrinsicWidths(publish, visit));
test('keyed tooltips wrap to the authored width and open only for live content', () =>
  visit(publish('keyed-tooltip-content', tooltipFixture(), false), tooltipContent));

test('modal backdrop tint and blur stay behind the dialog across Escape and reopen', async () => {
  const source = `component App:
  action show:
    showModal("library")
  view:
    column:
      button "Open" press=show
      view backdrop-filter="blur(4px)" testId="preview":
        text "Preview"
      dialog id="library":
        ::backdrop:
          background-color="#33333380"
          backdrop-filter="blur(6px)"
        input aria-label="Search"
`;
  const html = publish('backdrop', source, false);
  await visit(html, async (page, url) => {
    await page.goto(url.href);
    const open = page.getByRole('button');
    const dialog = page.getByRole('dialog');
    await page.getByTestId('preview').evaluate(n => {
      n.style.backgroundImage = 'repeating-linear-gradient(90deg, black 0 1px, white 1px 3px)';
      n.animate({ backgroundPositionX: ['0px', '30px'] }, { duration: 1000, iterations: Infinity });
    });
    const field = page.getByRole('textbox');
    expect(await page.getByTestId('preview').evaluate(n => getComputedStyle(n).backdropFilter)).toBe('blur(4px)');
    for (let i = 0; i < 2; i++) {
      await open.click();
      expect(await dialog.evaluate(n => {
        const part = getComputedStyle(n, '::backdrop');
        return [n.matches(':modal'), part.backgroundColor, part.backdropFilter,
          getComputedStyle(n).filter, getComputedStyle(n).backdropFilter];
      })).toEqual([true, 'rgba(51, 51, 51, 0.5)', 'blur(6px)', 'none', 'none']);
      await open.evaluate(n => n.focus());
      expect(await field.evaluate(n => document.activeElement === n)).toBe(true);
      await page.keyboard.press('Escape');
      await dialog.waitFor({ state: 'hidden' });
      expect(await open.evaluate(n => document.activeElement === n)).toBe(true);
    }
  });
  const invalid = [
    source.replace('dialog id="library"', 'view id="library"'),
    source.replace('#33333380', '#333333;opacity:0'),
    ...['blur(-1px)', 'blur(10000px)', 'url(/filter)'].map(value => source.replace('blur(6px)', value)),
  ];
  for (const [i, bad] of invalid.entries()) {
    const { result } = build('invalid-backdrop-' + i, bad, false);
    expect(result.exitCode).toBe(1);
    expect(result.stdout.toString()).toContain('::backdrop');
  }
});

const comparisons = page => page.evaluate(() => {
  const host = [...document.querySelectorAll('*')].find(node => node.turnWork);
  return host.turnWork.maxima ?? 0;
});
function settled(page, id, value) {
  return fixtureReady(page, id, `document.querySelector('[data-testid=${id}]')?.textContent===${JSON.stringify(value)}`);
}

test('keyboard records work on capture without commands and preserve scalar keyup', async () => {
  const html = publish('key-capture', `component App:
  state down = ""
  state up = ""
  action record(key: string, e: KeyboardEvent):
    down = e.code
  action release(key: string):
    up = key
  view:
    column keycapture=record:
      input aria-label="Field" keyup=release
      text down testId="down"
      text up testId="up"
`, false);
  await visit(html, async (page, url) => {
    await page.goto(url.href);
    await page.getByRole('textbox').press('a');
    expect(await read(page, 'down')).toBe('KeyA');
    expect(await read(page, 'up')).toBe('a');
  });
});

test('keyboard records preserve native defaults except for handled shortcuts', async () => {
  const html = publish('shortcuts', `component App:
  state last = ""
  state count = 0
  action shortcut(key: string, e: KeyboardEvent):
    if !e.isComposing:
      last = key + e.key + e.code
      if e.ctrlKey || e.metaKey:
        preventDefault()
        stopPropagation()
        if e.shiftKey:
          count = count + 10
      elif e.repeat && e.altKey:
        count = count + 1
  action click:
    count = count + 1
  view:
    column:
      view tabindex=0 keydown=shortcut testId="canvas":
        text "Canvas"
      input aria-label="Edit"
      button "Apply" press=click
      text last testId="last"
      text count.toString() testId="count"
`, false);
  await visit(html, async (page, url) => {
    await page.goto(url.href);
    const canvas = page.getByTestId('canvas');
    const key = options => canvas.evaluate((node, options) => {
      let heard = false;
      const listen = () => { heard = true; };
      document.addEventListener('keydown', listen);
      const e = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...options });
      node.dispatchEvent(e);
      document.removeEventListener('keydown', listen);
      return [e.defaultPrevented, heard];
    }, options);
    expect(await key({ key: 'z', code: 'KeyZ', ctrlKey: true, shiftKey: true })).toEqual([true, false]);
    expect(await read(page, 'last')).toBe('zzKeyZ');
    expect(await key({ key: 'Enter', isComposing: true, metaKey: true })).toEqual([false, true]);
    expect(await read(page, 'last')).toBe('zzKeyZ');
    expect(await key({ key: 'ArrowRight', repeat: true, altKey: true })).toEqual([false, true]);
    expect(await read(page, 'count')).toBe('11');
    await page.getByRole('textbox').press('z');
    expect(await page.getByRole('textbox').inputValue()).toBe('z');
    await page.getByRole('button').press('Space');
    expect(await read(page, 'count')).toBe('12');
  });
});

test('reused components preserve percentage widths through startup and updates', () => componentPercent(publish, visit));
test('a function selects declared SVG artwork on startup and after a press', () => functionIcons(build, visit));

test('numeric styles reject unknown units and keep the last valid width', async () => {
  const source = readFileSync(join(import.meta.dir, 'numeric-lengths.contract.in'), 'utf8');
  const { result } = build('bad-unit', source.replace('width=size', 'display="grid" grid-template-columns=\`\${size}qu 1fr\`'), false);
  expect(result.exitCode).toBe(1);
  expect(result.stdout.toString() + result.stderr.toString()).toContain('grid-template-columns needs numeric slots');
  const unknown = build('bad-length-unit', source.replace('width=pct(size + delta)', 'width=\`\${size}qu\`'), false).result;
  expect(unknown.exitCode).toBe(1);
  expect(unknown.stdout.toString()).toContain('numeric slot followed by px or %');
  await visit(publish('numeric-domain', source, false), async (page, url) => {
    await page.goto(url.href);
    const widths = () => page.locator('[data-testid="box"], [data-testid="percent"], [data-testid="choice"], [data-testid="meter"]')
      .evaluateAll(nodes => nodes.map(node => node.getBoundingClientRect().width));
    expect(await widths()).toEqual([25, 50, 50, 50, 100]);
    for (const label of ['Invalid', 'Overflow', 'Invalid percentage']) {
      await page.getByRole('button', { name: label, exact: true }).click();
      expect(await widths()).toEqual([25, 50, 50, 50, 100]);
    }
    await page.getByText('Recover').click();
    expect(await widths()).toEqual([75, 150, 150, 150, 100]);
    expect(await page.getByTestId('root').evaluate(node => node.getBoundingClientRect().height / innerHeight)).toBeCloseTo(0.75, 3);
  });
});

controlAppearance(publish,visit);
test('numeric styles project a shared transform and keyed resource values', async () => {
  const { result, out } = build('graph', `type Point = { x: number }
component App:
  resource points = load() as shape Point[] else empty()
  view:
    column translate="10px 2px":
      for item, i in points key=i:
        column translate=\`\${item.x}px 2px\` scale=0.5 flex-grow=item.x testId="point":
          svg width=10 height=10:
            rect width=10 height=10
          button "Node"
`, false, { 'app.ts': 'export function load() { return [{ x: 0.5 }, { x: 20.25 }]; }' });
  expect(result.exitCode, result.stdout.toString() + result.stderr.toString()).toBe(0);
  await visit(readFileSync(join(out, 'index.html'), 'utf8'), async (page, url) => {
    await page.goto(url.href);
    const point = page.getByTestId('point').last();
    await point.waitFor({state: 'attached'});
    expect(await point.evaluate(n => [n.style.translate, getComputedStyle(n).scale, n.style.flexGrow, getComputedStyle(n.parentElement).translate]))
      .toEqual(['20.25px 2px', '0.5', '20.25', '10px 2px']);
  }, path => path.endsWith('.mjs') ? new Response(Bun.file(join(out, path))) : undefined);
});

test('numeric styles keep keyed controls mounted across fractional positions', async () => {
  const html = publish('numeric', `component App:
  state x = -8.5
  state size = 100
  state zoom = 1
  action step:
    x = x + 0.5
    size = size + 1
    zoom = 0.75
  view:
    column:
      button "Step" press=step
      column position="relative" width=size scale=zoom translate=\`\${x}px 2px\` testId="graph":
        for item, i in range(2) key=i:
          button "Node" position="absolute" left=x flex-grow=zoom testId="node"
      view display="grid" grid-template-columns=\`\${size}px 1fr\` testId="grid"
`, false);
  await visit(html, async (page, url) => {
    await page.goto(url.href);
    const node = await page.getByTestId('node').last().elementHandle();
    expect(await node.evaluate(n => n.style.left)).toBe('-8.5px');
    await page.getByText('Step').evaluate(n => {
      for (let i = 0; i < 20; i++) n.click();
    });
    expect(await node.evaluate(n => [n.isConnected, n.style.left, n.style.flexGrow])).toEqual([true, '1.5px', '0.75']);
    expect(await page.getByTestId('graph').evaluate(n => [n.style.width, n.style.scale, n.style.translate]))
      .toEqual(['120px', '0.75', '1.5px 2px']);
    expect(await page.getByTestId('grid').evaluate(n => n.style.gridTemplateColumns)).toBe('120px 1fr');
  });
});

test('backgrounds resolve finite theme names and validate hex colors in keyed rows', async () => {
  const source = readFileSync(join(import.meta.dir, 'swatch-themes.contract.in'), 'utf8');
  const { result, out } = build('swatches', source, false, {
    'app.ts': 'export function load() { return [{color:"#112233"}, {color:"#13aAbB"}]; }',
    'app.forma': 'forma Swatch\n\ntheme\n  red-soft = #ffaaaa\n  blue-soft = #aaaaff\n',
  });
  expect(result.exitCode, result.stdout.toString() + result.stderr.toString()).toBe(0);
  await visit(readFileSync(join(out, 'index.html'), 'utf8'), async (page, url) => {
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(url.href);
    const theme = () => page.getByTestId('theme').evaluate(node => getComputedStyle(node).backgroundColor);
    expect(await theme()).toBe('rgb(255, 170, 170)');
    await page.getByRole('button', {name:'Grow'}).click();
    expect(await theme()).toBe('rgb(170, 170, 255)');
    expect(await page.getByTestId('number').textContent()).toBe('75');
    expect(errors).toEqual([]);
    const rows = page.getByTestId('swatch');
    await rows.nth(1).waitFor();
    const colors = () => rows.evaluateAll(nodes => nodes.map(n => getComputedStyle(n).backgroundColor));
    const field = page.getByRole('textbox');
    for (let red = 0; red < 20; red++) {
      await field.fill('#' + red.toString(16).padStart(2, '0') + 'aBcD');
      expect(await colors()).toEqual([`rgb(${red}, 171, 205)`, 'rgb(19, 170, 187)']);
    }
    for (const invalid of ['#abc', '#000000;opacity:0', 'url(/image)', '#12345g']) {
      await field.fill(invalid);
      expect(await colors()).toEqual(['rgb(19, 171, 205)', 'rgb(19, 170, 187)']);
      expect(await rows.first().getAttribute('style')).not.toContain(invalid);
    }
    await field.fill('#FFFFFF');
    expect(await colors()).toEqual(['rgb(255, 255, 255)', 'rgb(19, 170, 187)']);
  }, path => path.endsWith('.mjs') ? new Response(Bun.file(join(out, path))) : undefined);
});

const rowsOnly = readFileSync(new URL('./fixtures/list-maximum-reply.contract', import.meta.url), 'utf8');

test('element geometry resolves the pressed row without a resize handler', async () => {
  const html = publish('geometry-rows', `component App:
  state width = 0
  action read:
    width = frame("pane").width
  view:
    column:
      text width.toString() testId="width"
      for item, i in range(2) key=i:
        column id="pane" width=(i == 0 ? 80 : 160):
          button "Read" press=read
`, false);
  await visit(html, async (page, url) => {
    await page.goto(url.href);
    await page.getByText('Read').last().click();
    expect(await read(page, 'width')).toBe('160');
    await page.getByText('Read').first().click();
    expect(await read(page, 'width')).toBe('80');
  });
});

test('element geometry tracks border boxes, transformed frames and natural height', async () => {
  const html = publish('geometry', readFileSync(new URL('./fixtures/geometry.contract', import.meta.url), 'utf8'), false);
  await visit(html, async (page, url) => {
    await page.goto(url.href);
    await settled(page, 'size', '120x40');
    await page.getByText('Read').click();
    expect(await read(page, 'bounds')).toBe('60/80');
    await page.getByText('Grow').click();
    await settled(page, 'size', '240x40');
    await page.getByText('Read').click();
    expect(await read(page, 'bounds')).toBe('120/96');
    expect(await page.locator('#pane').evaluate(n => n.offsetHeight)).toBe(40);
    await page.getByText('Hide').click();
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    expect(await read(page, 'samples')).toBe('2');
  });
});

test('a newly mounted list exposes a kept row to focus during the same turn', async () => {
  const html = publish('kept-reveal', `component App:
  state items = range(100)
  state show = false
  action jump:
    show = true
    scrollIntoView("choice-99", block="nearest")
    focus("choice-99")
  view:
    column:
      button "Jump" press=jump
      if show:
        column:
          list id="choices" virtualized=true height=160 keep-mounted=[some("99")]:
            for item in items key=item.toString():
              row height=32:
                button "Choice" id=\`choice-\${item}\`
`, false);
  await visit(html, async (page, url) => {
    await page.goto(url.href);
    await page.getByRole('button', {name:'Jump'}).click();
    expect(await page.evaluate(() => document.activeElement.id)).toBe('choice-99');
    expect(await page.locator('#choices').evaluate(node => node.scrollTop)).toBeGreaterThan(0);
  });
});

test('a capped list reveals a keyed row taller than its estimate', async () => {
  const html = publish('capped-reveal', `component App:
  state items = range(100)
  action jump:
    scrollIntoView("choices", "99", block="nearest", behavior="instant")
  view:
    column:
      button "Jump" press=jump
      list id="choices" virtualized=true min-height=0 max-height="min(10rem, 50vh)" estimated-item-height=32:
        for item in items key=item.toString():
          row height=(item >= 80 ? 51 : 32) id=\`choice-\${item}\`:
            text item.toString()
`, false);
  await visit(html, async (page, url) => {
    await page.goto(url.href);
    await page.locator('#choice-0').waitFor();
    const last = page.locator('#choice-99');
    expect(await last.count()).toBe(0);
    await page.getByRole('button').click();
    await page.evaluate(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))));
    const port = await page.locator('#choices').boundingBox();
    const row = await last.boundingBox();
    expect(row.y).toBeGreaterThanOrEqual(port.y);
    expect(row.y + row.height).toBeLessThanOrEqual(port.y + port.height);
  });
});

test('scroll commands see newly mounted cards and leave visible cards in place', async () => {
  const html = publish('reveal', `component App:
  state count = 3
  action reveal:
    count = 6
    scrollIntoView("card-4", block="nearest")
  view:
    column:
      button "Reveal" press=reveal
      scroll height=80 testId="list":
        for item, i in range(count) key=i:
          view id=\`card-\${i}\` height=40 min-height=40:
            text "Card"
`, false);
  await visit(html, async (page, url) => {
    await page.goto(url.href);
    const button = page.getByRole('button');
    const list = page.getByTestId('list');
    await button.click();
    expect(await list.evaluate(n => n.scrollTop)).toBe(120);
    await list.evaluate(n => { n.scrollTop = 140; });
    await button.click();
    expect(await list.evaluate(n => [n.scrollTop, window.scrollY])).toEqual([140, 0]);
  });
});

test('scroll offsets apply after resizing and preserve user movement on unchanged axes', async () => {
  const html = publish('offsets', `component App:
  state x = 12
  state y = 21
  state wide = false
  state edits = 0
  state observed = 0
  action moved(left: number, top: number):
    observed = left
  action zoom:
    wide = true
    x = 300
  action edit:
    edits = edits + 1
  action reset:
    y = 0
  view:
    column:
      button "Zoom" press=zoom
      button "Edit" press=edit
      button "Reset" press=reset
      text edits.toString()
      text observed.toString() testId="observed"
      scroll width=100 height=80 scrollLeft=x scrollTop=y scroll=moved testId="track":
        view width=(wide ? 360 : 160) height=240 min-height=240
`, false);
  await visit(html, async (page, url) => {
    await page.goto(url.href);
    const track = page.getByTestId('track');
    const offsets = () => track.evaluate(n => [n.scrollLeft, n.scrollTop]);
    expect(await offsets()).toEqual([12, 21]);
    await track.evaluate(n => { n.scrollTop = 50; });
    await page.getByText('Zoom').click();
    expect(await offsets()).toEqual([260, 50]);
    await track.evaluate(n => { n.scrollLeft = 67; });
    await settled(page, 'observed', '67');
    await page.getByText('Edit').click();
    expect(await offsets()).toEqual([67, 50]);
    await page.getByText('Reset').click();
    expect(await offsets()).toEqual([67, 0]);
  });
});

test('a context menu can run an action without taking the browser menu', async () => {
  const html = publish('context-menu', `component App:
  state count = 0
  action note:
    count = count + 1
  view:
    column:
      text "Menu" contextmenu=note testId="menu"
      text count.toString() testId="count"
`, false);
  expect(html).not.toContain('function pointerPayload');
  expect(html).not.toContain('setPointerCapture');
  await visit(html, async (page, url) => {
    await page.goto(url.href);
    const menu = page.getByTestId('menu');
    await menu.click();
    expect(await read(page, 'count')).toBe('0');
    await menu.evaluate(n => n.addEventListener('contextmenu', e => {globalThis.menuEvent = e;}, {capture: true, once: true}));
    await menu.click({button: 'right'});
    expect(await read(page, 'count')).toBe('1');
    expect(await page.evaluate(() => globalThis.menuEvent.defaultPrevented)).toBe(false);
  });
});

test('captured pointers stay on the pressed row and finish once', async () => {
  const html = publish('pointer-rows', readFileSync(new URL('./fixtures/pointer-rows.contract', import.meta.url), 'utf8'), false);
  await visit(html, async (page, url) => {
    await page.goto(url.href);
    const row = page.getByRole('button').last();
    await page.evaluate(() => {
      document.addEventListener('contextmenu', e => { globalThis.menuEvent = e; }, {capture: true, once: true});
    });
    await row.click({button: 'right'});
    expect(await read(page, 'sample')).toBe('1/mouse/2');
    expect(await page.evaluate(() => globalThis.menuEvent.defaultPrevented)).toBe(true);
    const node = await row.elementHandle();
    const { x, y } = await row.boundingBox();
    const border = await row.evaluate(n => n.clientLeft);
    await page.mouse.move(x + border + 10, y + 20);
    expect(await read(page, 'sample')).toBe('mouse/0/10');
    await page.mouse.down();
    await page.keyboard.down('Shift');
    await page.mouse.move(x + border + 130, y + 20);
    await page.keyboard.up('Shift');
    await node.evaluate(n => n.dispatchEvent(new PointerEvent('pointermove', { pointerId: 23 })));
    expect(await read(page, 'sample')).toBe('mouse/1/130/shift');
    await page.mouse.move(x + 10, y + 20);
    await page.mouse.up();
    expect(await read(page, 'counts')).toBe('1/1/0');
    await row.click();
    expect(await read(page, 'counts')).toBe('2/2/1');
    await page.mouse.down();
    await node.evaluate(n => n.releasePointerCapture(1));
    await page.mouse.move(x + 18, y + 20);
    await page.mouse.up();
    expect(await read(page, 'counts')).toBe('3/3/1');
    await row.press('Space');
    expect(await read(page, 'counts')).toBe('3/3/2');
    await page.mouse.down();
    await node.evaluate(n => n.dispatchEvent(new PointerEvent('pointercancel', { pointerId: 1 })));
    await page.mouse.up();
    expect(await read(page, 'counts')).toBe('4/4/2');
    await page.mouse.down();
    await page.getByText('Remove').evaluate(n => n.click());
    await page.mouse.up();
    expect(await node.evaluate(n => n.isConnected)).toBe(false);
    await row.click();
    expect(await read(page, 'counts')).toBe('6/5/3');

    const hold = await page.getByRole('button', { name: 'Hold' }).boundingBox();
    const cdp = await page.context().newCDPSession(page);
    const point = { x: hold.x + 40, y: hold.y + 20 };
    for (const [type, counts] of [['touchCancel', '7/6/3'], ['touchEnd', '8/7/4']]) {
      await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] });
      await cdp.send('Input.dispatchTouchEvent', { type, touchPoints: [] });
      expect(await read(page, 'counts')).toBe(counts);
    }
  });
});

function replaceOne(html, anchor, replacement) {
  expect(html.split(anchor)).toHaveLength(2);
  return html.replace(anchor, replacement);
}

test('control paint follows press, placeholder and keyboard focus', async () => {
  const html = publish('control-paint', `component App:
  view:
    column:
      button "Save" background-color="#ffffff":
        :active:
          background-color="#333333"
      view tabindex=0 testId="item" background-color="#ffffff":
        :hover:
          background-color="#abcdef"
        :focus-visible:
          background-color="#123456"
        text "Item"
      input aria-label="Field" placeholder="Search" color="#111111":
        ::placeholder:
          color="#333333"
      button "Disabled" disabled=true background-color="#ffffff":
        :active:
          background-color="#333333"
`, false);
  await visit(html, async (page, url) => {
    await page.goto(url.href);
    const save = page.getByRole('button', { name: 'Save' });
    const item = page.getByTestId('item');
    const field = page.getByRole('textbox');
    const background = node => node.evaluate(n => getComputedStyle(n).backgroundColor);
    await save.hover();
    await page.mouse.down();
    expect(await background(save)).toBe('rgb(51, 51, 51)');
    await page.mouse.up();
    expect(await background(save)).toBe('rgb(255, 255, 255)');
    const bounds = await item.boundingBox();
    await item.hover();
    expect(await background(item)).toBe('rgb(171, 205, 239)');
    await save.focus();
    await page.keyboard.press('Tab');
    expect(await background(item)).toBe('rgb(18, 52, 86)');
    expect(await item.boundingBox()).toEqual(bounds);
    await page.keyboard.press('Tab');
    expect(await background(item)).toBe('rgb(171, 205, 239)');
    expect(await field.evaluate(n => getComputedStyle(n, '::placeholder').color)).toBe('rgb(51, 51, 51)');
    await field.fill('Query');
    expect(await field.evaluate(n => getComputedStyle(n).color)).toBe('rgb(17, 17, 17)');
    const disabled = page.getByRole('button', { name: 'Disabled' });
    await disabled.hover();
    await page.mouse.down();
    expect(await background(disabled)).toBe('rgb(255, 255, 255)');
    await page.mouse.up();
  });
});

test('the cold scalar carrier admits a fitting list and refuses an oversized write', async () => {
  const out = join(work, 'cold-scalar.html');
  const fixture = Bun.spawnSync(['cargo', 'test', '-p', 'exact-static-web', '--lib',
    'publish_a_cold_scalar_bounded_list'], {
    cwd: root, env: {...process.env, CARGO_INCREMENTAL: '0', EXACT_COLD_SCALAR_LIST: out},
  });
  expect(fixture.exitCode, fixture.stdout.toString() + fixture.stderr.toString()).toBe(0);
  await visit(readFileSync(out, 'utf8'), async (page, url) => {
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(url.href);
    expect(errors).toEqual([]);
    expect(await read(page, 'tags')).toBe('initial');
    await page.getByTestId('save').click();
    expect(await read(page, 'tags')).toBe('a,b');
    await page.getByTestId('refuse').click();
    expect(await read(page, 'tags')).toBe('a,b');
  });
}, 120000);

for (const dev of [false, true]) {
  const mode = dev ? 'development' : 'release';
  test(`${mode} reply-only refusal has the declared shape failure`, async () => {
    const html = publish(`${mode}-reply-only-message`, rowsOnly, dev);
    await visit(html, async (page, url) => {
      if (dev) {
        await page.addInitScript(() => {
          window.replyErrors = [];
          window.Error = new Proxy(Error, {
            apply(target, receiver, args) {
              const error = Reflect.apply(target, receiver, args);
              window.replyErrors.push(error.message);
              return error;
            },
          });
        });
      }
      await page.route('https://bounds.example/rows', route => route.fulfill({
        json: [{ id: 1 }, { id: 2 }, { id: 3 }],
      }));
      await page.goto(url.href);
      await settled(page, 'resource', 'shape');
      expect(await read(page, 'rows')).toBe('0');
      if (dev) {
        expect(await page.evaluate(() => window.replyErrors))
          .toContain('rows: list length 3 exceeds the declared maximum 2');
      }
    });
  });
  test(`${mode} names the unavailable bounded app-data carrier`, () => {
    const fixture = join(root, 'apps/web-fixture/data');
    const module = readFileSync(join(fixture, 'app.ts'), 'utf8');
    const app = readFileSync(join(fixture, 'app.contract'), 'utf8')
      .replace('as shape number', 'as shape number[2]').replace('${answer}', '${answer.length}');
    const { result, out } = build(`${mode}-app-data`, app, dev, { 'app.ts': module });
    expect(result.exitCode).toBe(1);
    const { findings } = JSON.parse(result.stdout);
    expect(findings.some(({ message }) => message.includes('the resource must answer a number')
      && message.includes('list `answer` declares a maximum of 2')
      && message.includes('no enforcing carrier')), JSON.stringify(findings)).toBe(true);
    expect(existsSync(out)).toBe(false);
  });

  test(`${mode} persisted root lists hydrate only within their declared maximum`, async () => {
    const source = once(state, '= ["initial"]', '= ["initial"] persist');
    const html = publish(`${mode}-persisted`, source, dev);
    await visit(html, async (page, url) => {
      const ready = () => fixtureReady(page, 'capture', "!!document.querySelector('[data-testid=capture]')?.onclick");
      await page.goto(new URL('?tags=a,b', url).href);
      await ready();
      await page.getByTestId('capture').click();
      const key = await page.evaluate(() => Object.keys(localStorage).find(k => k.endsWith(':tags')));
      expect(key).toBeTruthy();
      await page.reload();
      await ready();
      expect(await read(page, 'tags')).toBe('a,b');
      await page.evaluate(k => localStorage.setItem(k, JSON.stringify(['a', 'b', 'c'])), key);
      await page.reload();
      await ready();
      expect(await read(page, 'tags')).toBe('initial');
    });
  });

  test.skipIf(!process.env.EXACT_WEB_BAKE)(`${mode} Rust app data admits only fitting baked lists`, async () => {
    const fixture = join(root, 'apps/web-fixture/data');
    const source = readFileSync(join(fixture, 'app.contract'), 'utf8')
      .replace('as shape number', 'as shape number[2]').replace('${answer}', '${answer.length}');
    const inputs = {
      'app.json': readFileSync(join(fixture, 'app.rust.json')),
      'rust/Cargo.toml': readFileSync(join(fixture, 'rust/Cargo.toml'), 'utf8').replaceAll('../../../../', root + '/'),
      'rust/src/lib.rs': `use exact_data_seam::{DataError, DataSource, Value};
struct Rows;
impl DataSource for Rows {
    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        match source {
            "countLetters" => {
                let text = args[0].as_str().ok_or_else(|| DataError::BadArguments("expected text".into()))?;
                Ok(Value::list(vec![Value::Number(1.0); text.len()]))
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }
}
exact_logic_abi::export!(Rows, Rows);
`,
    };
    const fits = build(`${mode}-rust-data-fitting`, source.replace('aaaaaabc', 'ab'), dev, inputs);
    expect(fits.result.exitCode, fits.result.stdout.toString() + fits.result.stderr.toString()).toBe(0);
    await visit(readFileSync(join(fits.out, 'answer/index.html'), 'utf8'), async (page, url) => {
      await page.goto(new URL('answer', url).href);
      expect(await read(page, 'data-answer')).toBe('2');
    });
    const overlong = build(`${mode}-rust-data-overlong`, source.replace('aaaaaabc', 'abc'), dev, inputs);
    expect(overlong.result.exitCode).toBe(1);
    const { findings } = JSON.parse(overlong.result.stdout);
    expect(findings.some(({ id, message }) => id === 'web.rust-bake-type'
      && message.includes('list: list length 3 exceeds the declared maximum 2')), JSON.stringify(findings)).toBe(true);
    expect(existsSync(overlong.out)).toBe(false);

    const pending = source.replace('component App:\n',
      'component App:\n  state query = "ab"\n  action change:\n    query = "abc"\n')
      .replace('countLetters("aaaaaabc")', 'countLetters(query)')
      .replace('    main:\n', '    main:\n      button press=change:\n        text "Change"\n');
    const called = build(`${mode}-rust-data-called`, pending, dev, inputs);
    expect(called.result.exitCode).toBe(1);
    const refusal = JSON.parse(called.result.stdout).findings;
    expect(refusal.some(({ id, message }) => id === 'web.rust-bake-carrier'
      && message.includes('list `answer` declares a maximum of 2')
      && message.includes('no enforcing carrier')), JSON.stringify(refusal)).toBe(true);
    expect(existsSync(called.out)).toBe(false);
  }, 240000);
  const oversizedReply = (entry, count) => async () => {
    // The release resource-only publication has its own decoder and delivery path.
    const source = entry === 'resource' ? rowsOnly : replies;
    let calls = 0;
    const html = origin => publish(`${mode}-${entry}`,
      entry === 'resource' ? source.replace('https://bounds.example', origin) : source, dev);
    const resourceAnswer = () => Response.json(Array.from({ length: count }, (_, id) => ({ id })));
    await visit(html, async (page, url) => {
      if (entry === 'mutation') await page.route('https://bounds.example/**', async route => {
        const resource = route.request().url().endsWith('/rows');
        if (resource) {
          await route.fulfill({ json: Array.from({ length: count }, (_, id) => ({ id })) });
        } else {
          calls++;
          if (calls === 3) await route.abort('aborted');
          else await route.fulfill({ json: calls === 1 ? [1, 2] : [1, 2, 3] });
        }
      });
      await page.goto(url.href);
      if (entry === 'mutation') {
        await settled(page, 'rows', '2');
        const before = dev ? await comparisons(page) : 0;
        await page.getByTestId('save').click();
        await settled(page, 'saved', '2');
        if (dev) expect(await comparisons(page) - before).toBe(1);
        await page.getByTestId('save').click();
      }
      await fixtureReady(page, 'reply reached the DOM', entry === 'resource'
        ? "document.querySelector('[data-testid=rows]')?.textContent==='3'||document.querySelector('[data-testid=resource]')?.textContent==='shape'"
        : `document.querySelector('[data-testid=pending]')?.textContent==='false'`);
      expect(await read(page, entry)).toBe('shape');
      expect(await read(page, entry === 'resource' ? 'rows' : 'saved')).toBe(entry === 'resource' ? '0' : '2');
      expect(calls).toBe(entry === 'resource' ? 1 : 2);
      if (entry === 'mutation') {
        expect(await read(page, 'mutation-message')).toContain('saved: list length 3 exceeds the declared maximum 2');
        const before = dev ? await comparisons(page) : 0;
        await page.getByTestId('save').click();
        await settled(page, 'mutation', 'offline');
        expect(await read(page, 'saved')).toBe('2');
        expect(calls).toBe(3);
        if (dev) expect(await comparisons(page) - before).toBe(0);
      } else if (dev) {
        expect(await comparisons(page)).toBe(1);
      }
    }, path => {
      if (path === '/rows') {
        calls++;
        return resourceAnswer();
      }
    });
  };
  test(`${mode} resource refuses oversized replies`, oversizedReply('resource', 3), 30000);
  test(`${mode} mutation refuses oversized replies`, oversizedReply('mutation', 2), 30000);

  const stateMaximum = operation => async () => {
    const source = operation === 'typed write'
      ? state.slice(state.indexOf('component App:')).replace(
        /  action submit:[\s\S]*?  action capture:/,
        '  state input = "a,b,c"\n  action capture:',
      ).replace(/      input .*\n/, '').replace('searchParam(top(nav), "tags")', 'input')
      : operation === 'visit restore' ? ownedVisit(state) : state;
    const html = publish(`${mode}-${operation.replace(' ', '-')}`, source, dev);
    await visit(html, async (page, url) => {
      const errors = [];
      page.on('pageerror', error => errors.push(error.message));
      const ready = () => fixtureReady(page, 'capture', "!!document.querySelector('[data-testid=capture]')?.onclick");
      if (operation !== 'visit restore') {
        await page.goto(new URL('?tags=a,b,c', url).href);
        await ready();
        const before = dev ? await comparisons(page) : 0;
        await page.getByTestId('capture').click();
        expect(await read(page, 'before')).toBe('initial');
        expect(await read(page, 'tags')).toBe('initial');
        if (dev) expect(await comparisons(page) - before).toBe(1);
        if (operation === 'typed write') {
          if (dev) {
            const verdict = await page.evaluate(() =>
              [...document.querySelectorAll('*')].find(node => node.turnWork).exact.verdict);
            expect(verdict).toBe('CommitRefused');
          }
          expect(errors).toEqual([]);
          return;
        }
      }
      await page.goto(new URL('?tags=a,b', url).href);
      await ready();
      const before = dev ? await comparisons(page) : 0;
      await page.getByTestId('capture').click();
      expect(await read(page, 'before')).toBe('changed');
      expect(await read(page, 'tags')).toBe('a,b');
      if (dev) expect(await comparisons(page) - before).toBe(1);
      if (operation === 'search split') return;
      await page.reload();
      await ready();
      expect(await read(page, 'tags')).toBe('a,b');
      if (dev) expect(await comparisons(page)).toBe(2);
      await page.evaluate(() => {
        const entry = navigation.currentEntry.getState();
        const row = entry.kept[entry.router.stack.at(-1)[0]];
        const slot = row.findIndex(value => Array.isArray(value) && value.join(',') === 'a,b');
        if (slot < 0) throw Error('The accepted list was absent from the real visit record');
        row[slot] = ['a', 'b', 'c'];
        navigation.updateCurrentEntry({ state: entry });
      });
      await page.reload();
      await ready();
      expect(await read(page, 'tags')).toBe('initial');
      expect(await read(page, 'before')).toBe('changed');
      if (dev) expect(await comparisons(page)).toBe(2);
      expect(await read(page, 'literal')).toBe('restore(saved.slots); visitRecord() function array(v)');
      expect(errors).toEqual([]);
    });
  };
  test(`${mode} search split enforces the state maximum`, stateMaximum('search split'), 30000);
  test(`${mode} visit restore enforces the state maximum`, stateMaximum('visit restore'), 30000);
  test(`${mode} typed write enforces the state maximum`, stateMaximum('typed write'), 30000);

  test(`${mode} restores nested maxima in the browser visit state`, async () => {
    const source = state.replace('  state tags:', '  state batches: string[2][] = [["initial"]]\n  state tags:')
      .replace('    before = "changed"', '    before = "changed"\n    batches = batches')
      .replace('      text before testId="before"', '      text before testId="before"\n      text batches.length.toString() testId="batches"');
    const html = publish(`${mode}-nested-visit`, ownedVisit(source), dev);
    const exercise = (document, seeded = false) => visit(document, async (page, url) => {
      await page.goto(new URL('?tags=a,b', url).href);
      const ready = () => fixtureReady(page, 'restore nested state',
        "!!document.querySelector('[data-testid=capture]')?.onclick");
      await ready();
      await page.getByTestId('capture').click();
      const restore = async (count, overflow) => {
        await page.evaluate(({ count, overflow }) => {
          const entry = navigation.currentEntry.getState();
          const row = entry.kept[entry.router.stack.at(-1)[0]];
          const slot = row.findIndex(value => Array.isArray(value) && Array.isArray(value[0]));
          if (slot < 0) throw Error('The nested list was absent from the real visit record');
          row[slot] = Array.from({ length: count }, () => ['accepted']);
          if (overflow) row[slot][count - 1].push('other', 'extra');
          navigation.updateCurrentEntry({ state: entry });
        }, { count, overflow });
        const start = performance.now();
        await page.reload();
        await ready();
        expect(await read(page, 'batches')).toBe(overflow ? '1' : String(count));
        expect(await read(page, 'before')).toBe('changed');
        if (dev) {
          const total = await comparisons(page);
          console.info(`nested visit: ${count} items, ${total} comparisons including boot, ${(performance.now() - start).toFixed(1)} ms`);
          return total;
        }
      };
      if (seeded) return restore(64, true);
      const small = await restore(8, false);
      const large = await restore(64, false);
      if (dev) expect(large - small).toBe(56);
      await restore(64, true);
    });
    await exercise(html);
    const missingBound = once(html, 'keptBounds(row.slice())', 'row');
    await expect(exercise(missingBound, true)).rejects.toThrow('Received: "64"');
  }, 30000);

  test(`${mode} typed write work follows the plan with tabs and scrollers`, async () => {
    for (const tabs of [false, true]) for (const scroller of [false, true]) for (const bounded of [false, true]) {
      let source = state;
      if (tabs) source = source.replace('  home "/"', '  tab home "/"\n  tab other "/other"');
      if (scroller) source = source.replace('    column:\n', '    scroll height=60 overflow-y="auto" testId="scroll":\n');
      if (!bounded) source = source.replace('string[2]', 'string[]');
      const html = publish(`${mode}-selection-${+tabs}${+scroller}${+bounded}`, source, dev);
      await visit(html, async (page, url) => {
        await page.goto(new URL('?tags=a,b,c', url).href);
        const cold = await page.evaluate(text => new DOMParser().parseFromString(text, 'text/html')
          .querySelector('[data-testid=tags]').textContent, html);
        expect(cold).toBe('initial');
        await fixtureReady(page, 'selected write', "!!document.querySelector('[data-testid=capture]')?.onclick");
        expect(await read(page, 'tags')).toBe(cold);
        expect(await page.getByTestId('scroll').count()).toBe(Number(scroller));
        const before = dev ? await comparisons(page) : 0;
        await page.getByTestId('capture').click();
        expect(await read(page, 'tags')).toBe(bounded ? 'initial' : 'a,b,c');
        if (dev) expect(await comparisons(page) - before).toBe(Number(bounded));
      });
    }
  }, 30000);

  test(`${mode} nested reply checks each reached maximum once`, async () => {
    const source = rowsOnly.replace('id: number', 'ids: number[64]').replaceAll('Row[2]', 'Row[]');
    const html = publish(`${mode}-nested`, source, dev);
    async function observe(product, lists, items) {
      let result, attempts = 0;
      const start = performance.now();
      await visit(product, async (page, url) => {
        await page.route('https://bounds.example/rows', async route => {
          attempts++;
          await route.fulfill({ json: Array.from({ length: lists }, (_, i) => ({
            ids: Array.from({ length: items }, (_, j) => i + j),
          })) });
        });
        await page.goto(url.href);
        await fixtureReady(page, 'nested reply', `document.querySelector('[data-testid=rows]')?.textContent==='${lists}'||document.querySelector('[data-testid=resource]')?.textContent==='shape'`);
        result = [await read(page, 'resource'), await read(page, 'rows')];
        if (dev) result.push(await comparisons(page));
      });
      if (dev) console.info(`nested reply: ${lists} lists of ${items}, ${result[2]} comparisons, ${(performance.now() - start).toFixed(1)} ms`);
      expect(attempts).toBe(1);
      return result;
    }
    const check = (result, lists) => {
      const outcome = lists === 0 ? ['shape', '0'] : ['ok', String(lists)];
      expect(result).toEqual(dev ? [...outcome, lists || 1] : outcome);
    };
    for (const lists of [1, 64]) for (const items of [8, 64])
      check(await observe(html, lists, items), lists);
    check(await observe(html, 1, 65), 0);
    const relaxed = replaceOne(html, 'if(v.length>n)', 'if(v.length>n+1)');
    const acceptedTooMany = await observe(relaxed, 1, 65);
    expect(acceptedTooMany).toEqual(dev ? ['ok', '1', 1] : ['ok', '1']);
    expect(() => check(acceptedTooMany, 0)).toThrow();
    if (dev) {
      const count = '$work.maxima=($work.maxima||0)+1;';
      const repeated = replaceOne(html, count, count + "if(v.length>n)throw Error('seeded list limit');" + count);
      const repeatedWork = await observe(repeated, 64, 8);
      expect(repeatedWork).toEqual(['ok', '64', 128]);
      expect(() => check(repeatedWork, 64)).toThrow();
    }
  }, 30000);
}

const savedRows = `type Batch = { values: number[2] }
source load() -> DESTINATION:
  url "https://bounds.example/rows"
component App:
  resource rows = load() as shape DESTINATION else empty()
  state saved: DESTINATION = []
  action save:
    saved = rows
  view:
    column:
      text rows.length.toString() testId="rows"
      text saved.length.toString() testId="saved"
      button press=save testId="save":
        text "Save"
`;

for (const dev of [false, true]) {
  const mode = dev ? 'development' : 'release';
  test(`${mode} writing admitted reply rows adds zero item visits`, async () => {
    const inspect = async (html, items, bounded) => {
      let result;
      let requests = 0;
      const instrument = origin => {
        const page = html(origin);
        if (!dev) return page;
        return replaceOne(page, 'return {value:row.decode(parsed)};',
          "return {value:new Proxy(row.decode(parsed),{get(list,key){if(globalThis.countItems&&typeof key==='string'&&/^[0-9]+$/.test(key))globalThis.itemVisits++;return Reflect.get(list,key)}})};");
      };
      await visit(instrument, async (page, url) => {
        await page.goto(url.href);
        await settled(page, 'rows', String(items));
        if (dev) {
          result = await page.evaluate(() => {
            globalThis.itemVisits = 0;
            globalThis.countItems = true;
            const work = [...document.querySelectorAll('*')].find(node => node.turnWork).turnWork;
            const before = work.maxima ?? 0;
            const start = performance.now();
            try { document.querySelector('[data-testid=save]').click(); }
            finally { globalThis.countItems = false; }
            return {
              visits: globalThis.itemVisits,
              comparisons: (work.maxima ?? 0) - before,
              ms: performance.now() - start,
            };
          });
        } else {
          await page.getByTestId('save').click();
        }
        expect(await read(page, 'saved')).toBe(String(items));
      }, path => {
        if (path !== '/rows') return;
        requests++;
        return Response.json(Array.from({ length: items }, (_, i) => ({ values: [i, i + 1] })));
      });
      expect(requests).toBe(1);
      if (dev) console.info(`admitted write, ${bounded ? 'bounded' : 'open'} destination: ${items} rows, ${result.visits} item visits, ${result.comparisons} comparisons, ${result.ms.toFixed(3)} ms`);
      return result;
    };

    const accepts = ({ visits, comparisons }, bounded) => {
      if (visits !== 0) throw Error(`typed write visited ${visits} admitted rows`);
      expect(comparisons).toBe(Number(bounded));
    };
    for (const bounded of [false, true]) for (const items of [8, 64]) {
      const app = savedRows.replaceAll('DESTINATION', bounded ? 'Batch[64]' : 'Batch[]');
      const fixture = (suffix, transform = html => html) => origin => transform(
        publish(`${mode}-saved-rows-${+bounded}-${items}${suffix}`, app.replace('https://bounds.example', origin), dev),
      );
      const work = await inspect(fixture(''), items, bounded);
      if (dev) {
        accepts(work, bounded);
        const seeded = await inspect(fixture('-repeat', html => replaceOne(html,
          'function write(i,v){edits.push([i,v]);}',
          'function write(i,v){v.forEach(item=>$max(item[0],2,"saved[].values"));edits.push([i,v]);}',
        )), items, bounded);
        expect(() => accepts(seeded, bounded)).toThrow(`typed write visited ${items} admitted rows`);
      }
    }
  }, 30000);
}
